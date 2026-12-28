@preconcurrency import AVKit
import CoreImage
import SwiftUI

#if os(iOS)
  import UIKit
#endif

#if os(macOS)
  import AppKit
#endif

#if os(iOS)
  final class PlaybackSurface: UIView {
    override static var layerClass: AnyClass { AVPlayerLayer.self }
    var video: AVPlayerLayer? { layer as? AVPlayerLayer }
  }

  struct InlinePlayer: UIViewRepresentable {
    let model: PlayerModel
    var standardRange = false
    func makeUIView(context: Context) -> PlaybackSurface {
      let view = PlaybackSurface()
      view.video?.preferredDynamicRange = standardRange ? .standard : .high
      view.video?.player = model.native
      if let layer = view.video, AVPictureInPictureController.isPictureInPictureSupported() {
        let controller = AVPictureInPictureController(playerLayer: layer)
        controller?.canStartPictureInPictureAutomaticallyFromInline =
          UserDefaults.standard.object(forKey: "autoPIP") as? Bool ?? true
        Task { @MainActor [weak view] in
          guard !model.finished, view?.video?.player === model.native else { return }
          model.floating = controller
        }
      }
      return view
    }
    func updateUIView(_ view: PlaybackSurface, context: Context) {
      view.video?.preferredDynamicRange = standardRange ? .standard : .high
      view.video?.player = model.native
    }
  }

#else
  final class PlaybackSurface: NSView, @MainActor AVPictureInPictureControllerDelegate {
    weak var model: PlayerModel?
    private weak var restoringWindow: NSWindow?
    private weak var fullscreenWindow: NSWindow?
    private var exitingFullscreen = false
    private var restoreAfterExit = false

    // Avoid leaving the empty player in its own Space while PiP is on the
    // library desktop. Restore the same window, without opening a new session.
    func pictureInPictureControllerDidStartPictureInPicture(
      _ controller: AVPictureInPictureController
    ) {
      guard let window = attachedWindow(for: controller), window.styleMask.contains(.fullScreen)
      else { return }
      fullscreenWindow = window
      exitingFullscreen = true
      NotificationCenter.default.addObserver(
        self, selector: #selector(didExitFullscreen), name: NSWindow.didExitFullScreenNotification,
        object: window)
      window.toggleFullScreen(nil)
    }

    @objc private func didExitFullscreen(_ notification: Notification) {
      NotificationCenter.default.removeObserver(
        self, name: NSWindow.didExitFullScreenNotification, object: notification.object)
      exitingFullscreen = false
      if restoreAfterExit, let controller = model?.floating { restoreFullscreen(controller) }
    }

    private func restoreFullscreen(_ controller: AVPictureInPictureController) {
      guard let original = fullscreenWindow, attachedWindow(for: controller) === original else {
        return
      }
      if exitingFullscreen {
        restoreAfterExit = true
        return
      }
      restoreAfterExit = false
      fullscreenWindow = nil
      if !original.styleMask.contains(.fullScreen) { original.toggleFullScreen(nil) }
    }

    private func attachedWindow(for controller: AVPictureInPictureController) -> NSWindow? {
      guard let model, !model.finished, model.floating === controller,
        video.player === model.native, let window, window.isVisible || window.isMiniaturized
      else { return nil }
      return window
    }

    // The main library and the player can be on different Spaces. Only a
    // system request to restore PiP should bring the original window forward.
    func pictureInPictureController(
      _ controller: AVPictureInPictureController,
      restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completion:
        @escaping (Bool) -> Void
    ) {
      restoringWindow = attachedWindow(for: controller)
      guard let window = restoringWindow else {
        completion(false)
        return
      }
      if window.isMiniaturized { window.deminiaturize(nil) }
      NSApp.activate()
      window.makeKeyAndOrderFront(nil)
      completion(true)
    }

    func pictureInPictureControllerDidStopPictureInPicture(
      _ controller: AVPictureInPictureController
    ) {
      // AVKit may change the key window while animating back across Spaces.
      defer { restoringWindow = nil }
      guard let window = restoringWindow, attachedWindow(for: controller) === window,
        !window.isMiniaturized
      else {
        fullscreenWindow = nil
        return
      }
      NSApp.activate()
      window.makeKeyAndOrderFront(nil)
      restoreFullscreen(controller)
    }

    let video = AVPlayerLayer()
    init(player: AVPlayer, standardRange: Bool) {
      super.init(frame: .zero)
      video.videoGravity = .resizeAspect
      video.preferredDynamicRange = standardRange ? .standard : .high
      video.player = player
      #if os(macOS)
        layer = video
        wantsLayer = true
      #else
        layer.addSublayer(video)
        isUserInteractionEnabled = false
      #endif
    }
    required init?(coder: NSCoder) { nil }
    #if os(macOS)
      override func hitTest(_ point: NSPoint) -> NSView? { nil }
    #else
      override func layoutSubviews() {
        super.layoutSubviews()
        video.frame = bounds
      }
    #endif
  }

  struct InlinePlayer: NSViewRepresentable {
    let model: PlayerModel
    var standardRange: Bool
    func makeNSView(context: Context) -> PlaybackSurface {
      let view = PlaybackSurface(player: model.native, standardRange: standardRange)
      if AVPictureInPictureController.isPictureInPictureSupported(),
        let controller = AVPictureInPictureController(playerLayer: view.video)
      {
        view.model = model
        controller.delegate = view
        Task { @MainActor [weak view] in
          guard !model.finished, view?.video.player === model.native else { return }
          model.floating = controller
        }
      }
      return view
    }
    func updateNSView(_ view: PlaybackSurface, context: Context) {
      view.video.preferredDynamicRange = standardRange ? .standard : .high
    }
    static func dismantleNSView(_ view: PlaybackSurface, coordinator: ()) {
      view.video.player = nil
    }
  }
#endif

extension PlayerModel {
  // PiP controls change AVPlayer directly, bypassing the app's play/pause buttons.
  func handleSystemRateChange(_ event: Notification, inPictureInPicture: Bool) {
    guard event.object as? AVPlayer === native, !finished, !ended, ready, error.isEmpty,
      let value = event.userInfo?[AVPlayer.rateDidChangeReasonKey] as? String
    else { return }
    let reason = AVPlayer.RateDidChangeReason(rawValue: value)
    let stopped = native.rate == 0
    guard stopped != paused else { return }
    if reason == .audioSessionInterrupted && stopped {
      pause(true)
      return
    }
    guard inPictureInPicture, reason == .setRateCalled, !primingSeek,
      !switchingAudio, scanDirection == 0
    else { return }
    pause(stopped, remote: true)
  }

  func toggleWindow() {
    guard let floating else { return }
    if floating.isPictureInPictureActive {
      floating.stopPictureInPicture()
    } else if floating.isPictureInPicturePossible {
      floating.startPictureInPicture()
    }
  }
  func stopPictureInPicture() {
    floating?.stopPictureInPicture()
    floating = nil
  }
}
