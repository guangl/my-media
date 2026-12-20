@preconcurrency import AVKit
import CoreImage
import SwiftUI

#if os(iOS)
  import UIKit
#endif

#if os(macOS)
  import AppKit

  private struct MiniPlayer: View {
    let model: PlayerModel
    @State private var hovering = false
    var body: some View {
      ZStack {
        Color.black
        VideoPlayer(player: model.native)
        if !model.pipCaption.isEmpty {
          VStack {
            Spacer()
            CaptionLabel(text: model.pipCaption, preview: true)
          }.padding(8)
        }
        if hovering || model.paused {
          Button {
            model.pause(!model.paused)
          } label: {
            Image(systemName: model.paused ? "play.fill" : "pause.fill")
              .foregroundStyle(.white).frame(width: 44, height: 44)
              .background(.black.opacity(0.55), in: Circle())
          }.buttonStyle(.plain).accessibilityLabel(model.paused ? "播放" : "暂停")
        }
      }.onHover { hovering = $0 }
    }
  }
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
  #if os(macOS)
    func toggleMiniWindow() {
      if let miniWindow, miniWindow.isVisible {
        closeWindow()
        return
      }
      let panel = NSPanel(
        contentRect: NSRect(x: 0, y: 0, width: 400, height: 225),
        styleMask: [.titled, .closable, .resizable, .fullSizeContentView, .nonactivatingPanel],
        backing: .buffered, defer: true)
      panel.isReleasedWhenClosed = false
      panel.isMovableByWindowBackground = true
      panel.hidesOnDeactivate = false
      panel.level = .floating
      panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
      panel.titlebarAppearsTransparent = true
      panel.titleVisibility = .hidden
      panel.contentView = NSHostingView(rootView: MiniPlayer(model: self))
      panel.minSize = NSSize(width: 240, height: 135)
      if let frame = NSApp.keyWindow?.screen?.visibleFrame {
        panel.setFrameOrigin(NSPoint(x: frame.maxX - 420, y: frame.minY + 20))
      }
      panel.orderFrontRegardless()
      miniWindow = panel
    }
  #endif
  func closeWindow() {
    #if os(macOS)
      miniWindow?.contentView = nil
      miniWindow?.close()
      miniWindow = nil
    #endif
    floating?.stopPictureInPicture()
    floating = nil
  }
}
