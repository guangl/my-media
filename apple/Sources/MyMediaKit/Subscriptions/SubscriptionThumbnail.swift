import Foundation
import MyMediaUI
import SwiftUI

extension SubscriptionSnapshot.Item {
  var privateItem: Bool {
    kind == SubscriptionKind.avCode.rawValue || typeName == SubscriptionKind.avCode.label
  }

  var thumbnail: URL? {
    guard !privateItem else { return nil }
    return SubscriptionThumbnail.trustedURL(image, kind: kind)
  }
}

struct SubscriptionThumbnail: View {
  let url: URL?
  let symbol: String
  var show: SubscriptionShow?

  nonisolated static func trustedURL(_ image: String?, kind: String?) -> URL? {
    guard kind != SubscriptionKind.avCode.rawValue, let image else { return nil }
    if image.hasPrefix("https://static.tvmaze.com/uploads/images/medium_portrait/") {
      guard kind == "series" else { return nil }
    } else if image.hasPrefix("https://image.tmdb.org/t/p/") {
      guard kind == "movie" || kind == "series" else { return nil }
    } else {
      guard kind == nil || kind == "anime",
        image.hasPrefix("https://lain.bgm.tv/") || image.hasPrefix("https://r2.anibt.net/")
      else { return nil }
    }
    return URL(string: image)
  }

  var body: some View {
    MediaArtwork(url: url, pixels: 160) { phase in
      if let image = phase.image {
        image.resizable().scaledToFill()
      } else {
        placeholder
      }
    }
    .frame(width: 54, height: 76)
    .background(.quaternary.opacity(0.5))
    .clipShape(RoundedRectangle(cornerRadius: 10))
    .accessibilityHidden(true)
  }

  private var placeholder: some View {
    let season = show?.season
    let colors: [Color] =
      switch symbol {
      case "lock.fill": [.purple, .indigo]
      case "film": [.orange, .brown]
      case "tv" where season == 1: [.indigo, .purple]
      default: [.teal, .blue]
      }
    return ZStack {
      LinearGradient(colors: colors, startPoint: .topLeading, endPoint: .bottomTrailing)
      Color.black.opacity(0.32)
      Circle().fill(.white.opacity(0.09)).offset(x: 10, y: 28)
      Circle().fill(.white.opacity(0.08)).offset(x: -12, y: 38)
      if symbol == "tv", let season, season > 0 {
        VStack(spacing: 0) {
          Text("SEASON").font(.system(size: 8, weight: .bold)).tracking(1)
          Text(String(format: "%02d", season)).font(
            .system(size: 25, weight: .bold, design: .rounded)
          )
          .minimumScaleFactor(0.7).lineLimit(1)
        }
      } else {
        Image(systemName: symbol).font(.title2)
      }
    }.foregroundStyle(.white)
  }
}
