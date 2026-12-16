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

  static func height(in windowHeight: CGFloat, expanded: Bool = true) -> CGFloat {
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
      HomeArtwork.height(in: windowHeight > 0 ? windowHeight : height, expanded: expanded)
    }
  }
}

extension View {
  func homeBannerFrame(expanded: Bool = true) -> some View {
    modifier(HomeBannerFrame(expanded: expanded))
  }
}
