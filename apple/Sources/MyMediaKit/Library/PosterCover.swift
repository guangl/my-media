import MyMediaUI
import SwiftUI

extension Clip {
  var usesJacket: Bool { provider == "av" && hasPoster }
}

struct PosterCover: View {
  @Environment(\.cinemaStyle) private var style
  let client: PlaybackClient
  let clip: Clip

  var body: some View {
    ArtworkFrame(aspect: PosterLayout.aspect, radius: CGFloat(style.radius)) {
      Thumbnail(client: client, clip: clip, width: 480, fill: true)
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
            Image(systemName: "film").foregroundStyle(.tertiary)
          }
        }
      } else {
        Image(systemName: "film").font(.title2)
      }
    }
  }
}
