import SwiftUI

/// A local illustration for the subscription cover. Even private lookups never
/// have to fetch a portrait or send a name to an image service.
struct SubscriptionLandscape: View {
  @Environment(\.dynamicTypeSize) private var typeSize
  private static let night = Color(red: 0.035, green: 0.09, blue: 0.16)
  private static let moon = Color(red: 1, green: 0.97, blue: 0.81)

  var body: some View {
    Canvas { context, size in
      let width = size.width
      let height = size.height
      let bounds = Path(CGRect(origin: .zero, size: size))
      let horizon = CGPoint(x: 0, y: height * 0.62)
      let center = CGPoint(x: width * 0.78, y: height * 0.36)
      let radius = min(width * 0.081, height * 0.155)
      context.fill(
        bounds,
        with: .linearGradient(
          Gradient(colors: [
            Self.night, Color(red: 0.065, green: 0.37, blue: 0.49),
            Color(red: 0.55, green: 0.89, blue: 0.81),
          ]), startPoint: .zero, endPoint: horizon))
      context.fill(
        bounds,
        with: .radialGradient(
          Gradient(colors: [Self.moon.opacity(0.7), .clear]), center: center, startRadius: 0,
          endRadius: radius * 3.7))
      context.fill(
        Path(
          ellipseIn: CGRect(
            x: center.x - radius, y: center.y - radius,
            width: radius * 2, height: radius * 2)), with: .color(Self.moon))
      var stars = Path()
      for index in 1...64 {
        let left = CGFloat(index * 71 % 131) / 131 * width
        let top = CGFloat(index * 31 % 73) / 180 * height
        let diameter = CGFloat(index % 3 + 1) * 0.55
        stars.addEllipse(in: CGRect(x: left, y: top, width: diameter, height: diameter))
      }
      context.fill(stars, with: .color(.white.opacity(0.65)))
      Self.water(in: &context, size: size, horizon: horizon, center: center.x)
      Self.islands(in: &context, size: size)
      context.fill(
        bounds,
        with: .linearGradient(
          Gradient(stops: [
            .init(color: Self.night, location: 0),
            .init(color: Self.night.opacity(0.9), location: 0.29),
            .init(color: Self.night.opacity(0.66), location: 0.57),
            .init(color: .clear, location: 0.74),
          ]), startPoint: .zero, endPoint: CGPoint(x: width, y: 0)))
    }
    .overlay(Self.night.opacity(typeSize >= .xxLarge ? 0.66 : 0))
    .allowsHitTesting(false).accessibilityHidden(true)
  }

  private static func water(
    in context: inout GraphicsContext, size: CGSize, horizon: CGPoint, center: CGFloat
  ) {
    let sea = CGRect(x: 0, y: horizon.y, width: size.width, height: size.height - horizon.y)
    context.fill(
      Path(sea),
      with: .linearGradient(
        Gradient(colors: [
          Color(red: 0.31, green: 0.72, blue: 0.7), Color(red: 0.04, green: 0.32, blue: 0.42),
          night,
        ]), startPoint: horizon, endPoint: CGPoint(x: 0, y: sea.maxY)))
    var ripples = Path()
    var reflection = Path()
    for index in 1...90 {
      let depth = CGFloat(index) / 90
      let top = sea.minY + sea.height * depth * depth
      let position = CGFloat(index * 29 % 73) / 73
      let length = CGFloat(index % 6 + 1) * (1 + 5 * depth)
      ripples.addRect(CGRect(x: size.width * position, y: top, width: length * 2, height: 0.65))
      if index % 3 != 0 {
        let offset = (position - 0.5) * (18 + 45 * depth)
        reflection.addRect(
          CGRect(x: center + offset - length / 2, y: top, width: length, height: 1))
      }
    }
    context.fill(ripples, with: .color(.white.opacity(0.2)))
    context.fill(
      reflection,
      with: .linearGradient(
        Gradient(colors: [moon, .clear]), startPoint: horizon,
        endPoint: CGPoint(x: 0, y: sea.maxY)))
  }

  private static func islands(in context: inout GraphicsContext, size: CGSize) {
    func point(_ left: CGFloat, _ top: CGFloat) -> CGPoint {
      CGPoint(x: size.width * left, y: size.height * top)
    }
    func ridge(_ points: [CGPoint], color: Color) {
      var path = Path()
      path.addLines(points)
      path.closeSubpath()
      context.fill(path, with: .color(color))
    }
    ridge(
      [
        point(0, 0.14), point(0.34, 0.26), point(0.45, 0.43), point(0.49, 0.4),
        point(0.56, 0.48), point(0.59, 0.47), point(0.72, 0.59), point(0.8, 0.62), point(0, 0.62),
      ], color: Color(red: 0.1, green: 0.38, blue: 0.46).opacity(0.62))
    ridge(
      [
        point(1, 0.3), point(0.96, 0.33), point(0.9, 0.46), point(0.88, 0.45),
        point(0.83, 0.55), point(0.74, 0.6), point(0.69, 0.64), point(1, 0.64),
      ], color: Color(red: 0.08, green: 0.33, blue: 0.39))
    ridge(
      [
        point(0, 0.21), point(0.35, 0.43), point(0.4, 0.39), point(0.5, 0.55),
        point(0.54, 0.56), point(0.63, 0.65), point(0.72, 0.68), point(0, 0.68),
      ], color: Color(red: 0.04, green: 0.21, blue: 0.3))
    let shore = Color(red: 0.02, green: 0.1, blue: 0.17)
    ridge(
      [
        point(1, 0.53), point(0.92, 0.61), point(0.88, 0.7), point(0.81, 0.73),
        point(0.87, 0.75), point(0.94, 0.78), point(1, 0.9),
      ], color: shore)
    for index in 0..<30 {
      let fraction = CGFloat(index) / 30
      let base = point(1 - fraction * 0.15, 0.58 + fraction * 0.16)
      let height = size.height * (0.23 - 0.18 * fraction) * CGFloat(index * 7 % 11 + 5) / 15
      ridge(
        [
          base, CGPoint(x: base.x - height * 0.2, y: base.y),
          CGPoint(x: base.x, y: base.y - height), CGPoint(x: base.x + height * 0.2, y: base.y),
        ], color: shore)
    }
  }
}
