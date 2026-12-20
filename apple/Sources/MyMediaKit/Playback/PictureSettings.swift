import AVKit
import SwiftUI

struct VideoSurface: View {
  let player: PlayerModel
  let standardRange: Bool
  let revision: UUID

  var body: some View {
    ZStack {
      Color.clear
      if player.engine == "apple" {
        InlinePlayer(model: player, standardRange: standardRange).id(revision).allowsHitTesting(
          false)
      }
      #if os(macOS)
        if player.mpv != nil { SoftwarePipSurface(model: player).allowsHitTesting(false) }
      #endif
      if player.mpv != nil { PlaybackDisplayLink(model: player).allowsHitTesting(false) }
      if let image = player.image {
        Image(decorative: image, scale: 1)
          .allowedDynamicRange(standardRange ? .standard : .high).resizable().scaledToFit()
      }
    }
  }
}

struct PictureSettings: Equatable {
  var fill = UserDefaults.standard.bool(forKey: "videoFill")
  var automaticCrop = false
  var angle = 0
  var zoom = 1.0
  var horizontal = 0.0
  var vertical = 0.0
  var brightness = 0.0
  var saturation = 1.0
  var contrast = 1.0

  func scale(view: CGSize, video: CGSize) -> CGFloat {
    guard view.width > 0, view.height > 0, video.width > 0, video.height > 0 else { return zoom }
    let landscape = angle % 180 == 0
    let width = view.width / (landscape ? video.width : video.height)
    let height = view.height / (landscape ? video.height : video.width)
    let original = min(view.width / video.width, view.height / video.height)
    return zoom * (fill ? max(width, height) : min(width, height)) / original
  }
}

struct PictureEffect: ViewModifier {
  @Environment(\.displayScale) private var displayScale
  let settings: PictureSettings
  let player: PlayerModel

  private func pixelSize(_ size: CGSize) -> CGSize {
    let zoom = displayScale * max(1, settings.zoom)
    let rotated = settings.angle % 180 != 0
    return CGSize(
      width: (rotated ? size.height : size.width) * zoom,
      height: (rotated ? size.width : size.height) * zoom)
  }

  private var videoSize: CGSize {
    if let image = player.image { return CGSize(width: image.width, height: image.height) }
    return player.native.currentItem?.presentationSize ?? .zero
  }

  func body(content: Content) -> some View {
    GeometryReader { proxy in
      content.frame(width: proxy.size.width, height: proxy.size.height)
        .rotationEffect(.degrees(Double(settings.angle)))
        .scaleEffect(settings.scale(view: proxy.size, video: videoSize))
        .offset(x: settings.horizontal * proxy.size.width, y: settings.vertical * proxy.size.height)
        .brightness(settings.brightness)
        .contrast(settings.contrast)
        .saturation(settings.saturation)
        .onChange(of: pixelSize(proxy.size), initial: true) { _, size in
          player.renderPixels = size
        }
    }.clipped()
  }
}
