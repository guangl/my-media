import AVKit
import SwiftUI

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

  extension PlayerModel {
    func toggleWindow() {
      guard let floating else { return }
      if floating.isPictureInPictureActive {
        floating.stopPictureInPicture()
      } else if floating.isPictureInPicturePossible {
        floating.startPictureInPicture()
      }
    }
    func closeWindow() {
      floating?.stopPictureInPicture()
      floating = nil
    }
  }
#else
  private struct MiniPlayer: View {
    @AppStorage("forceStandardRange") private var standardRange = false
    let model: PlayerModel
    var body: some View {
      ZStack {
        Color.black
        if let frame = model.image {
          Image(decorative: frame, scale: 1)
            .allowedDynamicRange(standardRange ? .standard : .high).resizable().scaledToFit()
        } else {
          VideoPlayer(player: model.native).allowsHitTesting(false)
        }
      }.onTapGesture { model.pause(!model.paused) }
    }
  }

  extension PlayerModel {
    func toggleWindow() {
      if floating?.isVisible == true {
        closeWindow()
        return
      }
      let panel = NSPanel(
        contentRect: NSRect(x: 0, y: 0, width: 420, height: 236),
        styleMask: [.titled, .closable, .resizable, .nonactivatingPanel], backing: .buffered,
        defer: false)
      panel.title = "MyMedia"
      panel.isReleasedWhenClosed = false
      panel.level = .floating
      panel.hidesOnDeactivate = false
      panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
      panel.contentView = NSHostingView(rootView: MiniPlayer(model: self))
      panel.center()
      panel.orderFrontRegardless()
      floating = panel
    }
    func closeWindow() {
      floating?.contentView = nil
      floating?.close()
      floating = nil
    }
  }
#endif
