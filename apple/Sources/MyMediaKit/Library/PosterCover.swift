import MyMediaUI
import SwiftUI

extension Clip {
  var usesJacket: Bool { provider == "av" && hasPoster }

  func posterWidth(points: CGFloat, scale: CGFloat) -> Int {
    // A landscape jacket uses only its right half in a portrait frame.
    let spread = usesJacket && thumbnail.hasSuffix("-1440-q90-v1.webp")
    let pixels = points * scale * (spread ? 2 : 1)
    if pixels <= 240 { return 240 }
    return pixels <= 480 ? 480 : 960
  }
}

struct PosterCover: View {
  @Environment(\.cinemaStyle) private var style
  @Environment(\.displayScale) private var scale
  let client: PlaybackClient
  let clip: Clip

  var body: some View {
    ArtworkFrame(aspect: PosterLayout.aspect, radius: CGFloat(style.radius)) {
      GeometryReader { box in
        let width = clip.posterWidth(points: box.size.width, scale: scale)
        Thumbnail(client: client, clip: clip, width: width, fill: true)
          .frame(width: box.size.width, height: box.size.height)
      }
    }
  }
}

struct Thumbnail: View {
  let client: PlaybackClient
  let clip: Clip
  var width = 480
  var fill = false
  var body: some View {
    ZStack {
      Color.secondary.opacity(0.07)
      if !clip.thumbnail.isEmpty {
        let url = URL(string: client.address)?.appending(path: clip.artwork(width: width))
        MediaArtwork(url: url, pixels: width * 3 / 2) { phase in
          if let image = phase.image {
            if fill && clip.usesJacket {
              // A full jacket has the front cover on the right. Keep portrait sources intact.
              GeometryReader { box in
                image.resizable().scaledToFill()
                  .frame(width: box.size.width, height: box.size.height, alignment: .trailing)
                  .clipped()
              }
            } else {
              image.resizable().aspectRatio(contentMode: fill ? .fill : .fit)
            }
          } else {
            Image(systemName: LocalMediaIcon.symbol(clip.libraryKind)).foregroundStyle(.tertiary)
          }
        }
      } else {
        Image(systemName: LocalMediaIcon.symbol(clip.libraryKind)).font(.title2)
      }
    }
  }
}
