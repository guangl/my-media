import MyMediaUI
import SwiftUI

#if os(iOS)
  struct LightArtworkFade: View {
    var body: some View {
      let surface = Cinema.surface(.light)
      LinearGradient(
        stops: [
          .init(color: .black.opacity(0.25), location: 0),
          .init(color: .clear, location: 0.27),
          .init(color: surface.opacity(0.84), location: 0.56),
          .init(color: surface, location: 0.86),
        ], startPoint: .top, endPoint: .bottom)
    }
  }
#endif

enum HomeArtwork {
  static func index(_ page: Int, count: Int) -> Int {
    guard count > 0 else { return 0 }
    return (page % count + count) % count
  }

  static func slideOffset(slot: Int, page: Int, width: CGFloat, drag: CGFloat) -> CGFloat {
    CGFloat(slot - page) * width + min(width, max(-width, drag))
  }

  static func height(in windowHeight: CGFloat, expanded: Bool = true) -> CGFloat {
    if windowHeight > 0 && windowHeight <= 480 {
      return max(260, windowHeight * 0.76)
    }
    let normal = max(340, windowHeight * 0.5)
    return expanded ? normal + min(120, normal * 0.13 / 0.55) : normal
  }

  static func extra(height: CGFloat) -> CGFloat {
    min(120, height * 0.13 / 0.68)
  }

  static func blend(extra: CGFloat, top: CGFloat, reduced: Bool) -> CGFloat {
    guard extra > 0 else { return 0 }
    if reduced { return 1 }
    let fraction = max(0, min(1, 1 + top / extra))
    return fraction * fraction * (3 - 2 * fraction)
  }
}

extension EnvironmentValues {
  @Entry var homeWindowHeight: CGFloat = 0
}

private struct HomeBannerFrame: ViewModifier {
  @Environment(\.homeWindowHeight) private var windowHeight
  let expanded: Bool

  func body(content: Content) -> some View {
    content.containerRelativeFrame(.vertical, alignment: .bottom) { height, _ in
      #if os(macOS)
        min(450, max(320, (windowHeight > 0 ? windowHeight : height) * 0.46))
      #else
        HomeArtwork.height(in: windowHeight > 0 ? windowHeight : height, expanded: expanded)
      #endif
    }
  }
}

extension View {
  func homeBannerFrame(expanded: Bool = true) -> some View {
    modifier(HomeBannerFrame(expanded: expanded))
  }
}

struct CinemaImage: View {
  @Environment(\.artworkRefresh) private var refresh
  let client: PlaybackClient
  let item: Clip
  var width = 960
  var extensionHeight: CGFloat = 0
  var blend: CGFloat = 0
  var onFailure: ((URL) -> Void)?
  @State private var failed = Set<URL>()
  private var source: URL? {
    if width <= 480, let still = item.detailImage(item.detail("still"), client: client),
      !failed.contains(still)
    {
      return still
    }
    return item.availableBackdrop(client, failed: failed)
  }
  var body: some View {
    GeometryReader { space in
      let size = space.size
      ZStack {
        LinearGradient(
          colors: [Color.indigo.opacity(0.42), Cinema.background], startPoint: .topTrailing,
          endPoint: .bottomLeading)
        if let url = source {
          MediaArtwork(url: url, pixels: width > 480 ? 1920 : 640) { phase in
            if let image = phase.image {
              if extensionHeight > 0 {
                extended(image, size: size)
              } else {
                image.resizable().scaledToFill()
                  #if os(macOS)
                    .frame(width: size.width, height: size.height, alignment: .top)
                  #endif
              }
            } else {
              if phase.error != nil {
                Color.clear.onAppear {
                  failed.insert(url)
                  if item.availableBackdrop(client, failed: failed) == nil,
                    let original = item.backdrop(client)
                  {
                    onFailure?(original)
                  }
                }
              } else if onFailure != nil && item.hasPoster {
                PosterCover(client: client, clip: item)
                  .frame(width: min(size.height * 0.48, size.width * 0.4))
                  .padding(.trailing, size.width * 0.10).padding(.bottom, 18)
                  .frame(width: size.width, height: size.height, alignment: .trailing)
              } else {
                fallback(size)
              }
            }
          }
        } else {
          fallback(size)
        }
      }.frame(width: size.width, height: size.height).clipped()
    }.accessibilityHidden(true)
      .onChange(of: refresh) { if !failed.isEmpty { failed.removeAll() } }
  }
  // Diffuse a second, undistorted copy behind the top edge of the full-resolution image.
  func extended(_ image: Image, size: CGSize) -> some View {
    let height = max(1, size.height - extensionHeight)
    return ZStack(alignment: .bottom) {
      image.resizable().scaledToFill()
        .frame(width: size.width, height: size.height, alignment: .top)
        .clipped().blur(radius: 72, opaque: true)
        .overlay(
          LinearGradient(
            colors: [.black.opacity(0.34), .clear],
            startPoint: .top, endPoint: .center))
      image.resizable().scaledToFill()
        .frame(width: size.width, height: height).clipped()
        .mask {
          LinearGradient(
            stops: [
              .init(color: .black.opacity(1 - blend), location: 0),
              .init(color: .black.opacity(1 - 0.56 * blend), location: 0.38),
              .init(color: .black, location: 1),
            ], startPoint: .top, endPoint: UnitPoint(x: 0.5, y: 68 / height))
        }
    }.frame(width: size.width, height: size.height).clipped()
  }

  @ViewBuilder private func fallback(_ size: CGSize) -> some View {
    if item.thumbnail.isEmpty {
      Image(systemName: "film").font(.largeTitle).foregroundStyle(.secondary)
    } else {
      Thumbnail(client: client, clip: item, width: width, fill: !item.hasPoster)
        .frame(width: size.width, height: size.height).clipped()
    }
  }
}

extension Clip {
  func backdrop(_ client: PlaybackClient) -> URL? {
    let path = detail("backdrop")

    if path.hasPrefix("https://image.tmdb.org/t/p/w500/") {
      return detailImage(path.replacingOccurrences(of: "/w500/", with: "/w1280/"), client: client)
    }
    return detailImage(path, client: client)
  }

  func availableBackdrop(_ client: PlaybackClient, failed: Set<URL>) -> URL? {
    [backdrop(client), detailImage(detail("backdrop"), client: client)]
      .compactMap { $0 }.first { !failed.contains($0) }
  }
}
