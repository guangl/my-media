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
        Image(systemName: symbol).foregroundStyle(.secondary)
      }
    }
    .frame(width: 38, height: 52)
    .background(.quaternary.opacity(0.5))
    .clipShape(RoundedRectangle(cornerRadius: 6))
    .accessibilityHidden(true)
  }
}
