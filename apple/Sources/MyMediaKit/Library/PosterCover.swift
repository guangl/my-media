import SwiftUI

extension Clip {
  var usesJacket: Bool { provider == "av" && hasPoster }
}

struct PosterCover: View {
  @Environment(\.cinemaStyle) private var style
  let client: PlaybackClient
  let clip: Clip

  var body: some View {
    Rectangle().fill(.primary.opacity(0.06))
      .aspectRatio(PosterLayout.aspect, contentMode: .fit)
      .overlay { Thumbnail(client: client, clip: clip, width: 480, fill: true) }
      .clipShape(.rect(cornerRadius: CGFloat(style.radius)))
      .shadow(color: .black.opacity(0.14), radius: 5, y: 2)
  }
}

struct Thumbnail: View {
  let client: PlaybackClient
  let clip: Clip
  var width = 480
  var fill = false
  var body: some View {
    ZStack {
      Color.indigo.opacity(0.2)
      if !clip.thumbnail.isEmpty {
        let url = URL(string: client.address)?.appending(path: clip.artwork(width: width))
        AsyncImage(url: url) { image in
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
        } placeholder: {
          Image(systemName: "film")
        }
      } else {
        Image(systemName: "film").font(.title2)
      }
    }
  }
}
