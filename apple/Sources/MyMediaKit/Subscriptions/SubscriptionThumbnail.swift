import Foundation
import MyMediaUI
import SwiftUI

extension SubscriptionSnapshot.Item {
  var privateItem: Bool {
    kind == SubscriptionKind.avCode.rawValue || typeName == SubscriptionKind.avCode.label
  }

  func localPoster(at address: String) -> URL? {
    SubscriptionThumbnail.localURL(image, at: address)
      ?? SubscriptionThumbnail.localURL(preparation?.details?.poster, at: address)
  }

  var thumbnail: URL? {
    return SubscriptionThumbnail.trustedURL(image, kind: kind)
  }
}

struct SubscriptionPosterFill: View {
  let image: Image
  let jacket: Bool

  var body: some View {
    GeometryReader { box in
      // Landscape jackets have the front on the right of the spine.
      image.resizable().scaledToFill()
        .frame(
          width: box.size.width, height: box.size.height, alignment: jacket ? .trailing : .center
        )
        .clipped()
    }
    .environment(\.layoutDirection, .leftToRight)
  }
}

struct SubscriptionThumbnail: View {
  let url: URL?
  let symbol: String
  var show: SubscriptionShow?
  var jacket = false

  nonisolated static func localURL(_ poster: String?, at address: String) -> URL? {
    guard let poster, let base = URL(string: address),
      poster.wholeMatch(
        of: #/\/images\/posters\/[a-f0-9]{64}-(?:1440-q90|(?:240|480|960)-q82)-v1\.webp/#) != nil
    else { return nil }
    return base.appending(path: String(poster.dropFirst()))
  }

  nonisolated static func trustedURL(_ image: String?, kind: String?) -> URL? {
    guard let image else { return nil }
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
    let spread = jacket || show?.kind == "av"
    MediaArtwork(url: url, pixels: spread ? 320 : 160) { phase in
      if let image = phase.image {
        SubscriptionPosterFill(image: image, jacket: spread)
      } else {
        if symbol == "film.stack" || show?.kind == "movie", let title = show?.displayTitle {
          SubscriptionCover(title: title)
        } else {
          placeholder
        }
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

struct SubscriptionCover: View {
  let title: String

  var body: some View {
    let tones: [Color] = [.indigo, .teal, .purple, .blue, .pink]
    let tone = tones[Int(title.utf8.reduce(0) { ($0 + Int($1)) % tones.count })]
    GeometryReader { box in
      ZStack {
        LinearGradient(
          colors: [tone, tone.mix(with: .black, by: 0.62)],
          startPoint: .topLeading, endPoint: .bottomTrailing)
        Circle().fill(.white.opacity(0.12)).offset(
          x: box.size.width * 0.36, y: -box.size.height * 0.36)
        Circle().fill(.white.opacity(0.08)).offset(
          x: -box.size.width * 0.28, y: box.size.height * 0.45)
        Text(String(title.prefix(1))).font(
          .system(size: box.size.width * 0.44, weight: .bold, design: .serif)
        )
        .foregroundStyle(.white)
      }
    }.clipped().accessibilityHidden(true)
  }
}

struct SubscriptionPosterImage: View {
  let title: String
  let original: URL?
  let preview: URL?
  var jacket = false

  var body: some View {
    GeometryReader { box in
      MediaArtwork(url: original ?? preview, pixels: 540) { phase in
        if let image = phase.image {
          SubscriptionPosterFill(image: image, jacket: jacket)
        } else if phase.error != nil, let preview, original != nil, preview != original {
          MediaArtwork(url: preview, pixels: 480) { fallback in
            if let image = fallback.image {
              SubscriptionPosterFill(image: image, jacket: jacket)
            } else {
              SubscriptionCover(title: title)
            }
          }
        } else {
          SubscriptionCover(title: title)
        }
      }.frame(width: box.size.width, height: box.size.height).clipped()
    }
  }
}
