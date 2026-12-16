import SwiftUI

struct WorkArtwork: View {
  let client: PlaybackClient
  let clip: Clip?
  let title: String
  let kind: String

  private var palette: (Color, String) {
    switch kind {
    case "movie": (.indigo, "film")
    case "series": (.teal, "tv")
    case "anime": (.pink, "sparkles")
    default: (.orange, "globe.asia.australia")
    }
  }

  var body: some View {
    if let clip, !clip.thumbnail.isEmpty {
      Thumbnail(client: client, clip: clip, fill: true)
    } else {
      LinearGradient(
        colors: [palette.0, Color(white: 0.09)], startPoint: .topLeading,
        endPoint: .bottomTrailing
      )
      .overlay {
        VStack(spacing: 10) {
          Image(systemName: palette.1).font(.title2)
          Text(title).font(.title3.bold()).lineLimit(3).minimumScaleFactor(0.55)
            .multilineTextAlignment(.center)
        }.foregroundStyle(.white).padding(6)
      }
      .accessibilityHidden(true)
    }
  }
}
