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
        Task { @MainActor in model.floating = controller }
      }
      return view
    }
    func updateUIView(_ view: PlaybackSurface, context: Context) {
      view.video?.preferredDynamicRange = standardRange ? .standard : .high
      view.video?.player = model.native
    }
  }

#else
  final class PlaybackSurface: NSView {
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
        Task { @MainActor [weak view] in
          guard view?.video.player === model.native else { return }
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
