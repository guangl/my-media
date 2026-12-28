import SwiftUI

// The raw values are also used by existing local and synced preferences.
public enum MediaAppearance: String, CaseIterable, Codable {
  case system = "跟随系统"
  case light = "浅色"
  case dark = "深色"

  public var scheme: ColorScheme? {
    switch self {
    case .light: .light
    case .dark: .dark
    case .system: nil
    }
  }
}

public struct MediaAppearancePicker: View {
  let title: String
  @Binding var selection: MediaAppearance

  public init(_ title: String, selection: Binding<MediaAppearance>) {
    self.title = title
    _selection = selection
  }

  public var body: some View {
    #if os(iOS)
      // Inset forms measure rows before applying the final horizontal margins.
      // A fixed vertical layout keeps the label and all three previews inside the cell.
      VStack(alignment: .leading, spacing: 10) {
        Text(title)
        choices
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .fixedSize(horizontal: false, vertical: true)
    #else
      MediaSettingRow(title) { choices }
    #endif
  }

  private var choices: some View {
    MediaChoiceGroup(
      title, selection: $selection, options: MediaAppearance.allCases.map { ($0, $0.rawValue) }
    ) { appearance in
      IslandPreview(appearance: appearance)
    }.frame(idealWidth: 380, maxWidth: 420)
  }
}

private struct IslandPreview: View {
  let appearance: MediaAppearance

  var body: some View {
    Color.clear.aspectRatio(1.9, contentMode: .fit)
      .overlay {
        Canvas { context, size in
          context.scaleBy(x: size.width / 304, y: size.height / 160)
          if appearance != .dark { Landscape(context: context, night: false).draw() }
          if appearance == .system {
            var mask = Path()
            mask.addLines([
              CGPoint(x: 176, y: 0), CGPoint(x: 304, y: 0), CGPoint(x: 304, y: 160),
              CGPoint(x: 128, y: 160),
            ])
            context.clip(to: mask)
          }
          if appearance != .light { Landscape(context: context, night: true).draw() }
        }
      }
  }
}

private struct Landscape {
  let context: GraphicsContext
  let night: Bool

  func draw() {
    sky()
    mountains()
    water()
  }

  private func color(_ day: Int, _ evening: Int) -> Color {
    let value = night ? evening : day
    return Color(
      red: Double((value >> 16) & 255) / 255, green: Double((value >> 8) & 255) / 255,
      blue: Double(value & 255) / 255)
  }

  private func gradient(_ colors: [Color], from top: CGFloat, to bottom: CGFloat) {
    context.fill(
      Path(CGRect(x: 0, y: top, width: 304, height: bottom - top)),
      with: .linearGradient(
        Gradient(colors: colors), startPoint: CGPoint(x: 0, y: top),
        endPoint: CGPoint(x: 0, y: bottom)))
  }

  private func ridge(_ fill: Color, _ points: [(Int, Int)]) {
    var path = Path()
    path.addLines(points.map { CGPoint(x: $0.0, y: $0.1) })
    context.fill(path, with: .color(fill))
  }

  private func sky() {
    gradient(
      [color(0x8FCAFF, 0x0C2048), color(0xFFE4C6, 0x285595), color(0xFFBBA4, 0x76A8EA)],
      from: 0, to: 120)
    if night {
      for index in 1...27 {
        let frame = CGRect(x: index * 67 % 304, y: index * 31 % 75, width: 2, height: 2)
        context.fill(Path(ellipseIn: frame), with: .color(.white.opacity(0.8)))
      }
      ridge(
        .white,
        [(122, 35), (124, 40), (129, 42), (124, 44), (122, 49), (120, 44), (115, 42), (120, 40)])
      ridge(
        .white,
        [(263, 24), (264, 28), (268, 29), (264, 30), (263, 34), (262, 30), (258, 29), (262, 28)])
      var moon = Path(ellipseIn: CGRect(x: 197, y: 17, width: 44, height: 44))
      moon = moon.subtracting(Path(ellipseIn: CGRect(x: 210, y: 7, width: 42, height: 42)))
      context.fill(moon, with: .color(.white))
    } else {
      context.fill(
        Path(ellipseIn: CGRect(x: 54, y: 23, width: 66, height: 66)),
        with: .color(.white.opacity(0.24)))
      context.fill(
        Path(ellipseIn: CGRect(x: 64, y: 33, width: 46, height: 46)),
        with: .color(Color(red: 1, green: 0.99, blue: 0.89)))
      ridge(.white.opacity(0.7), [(18, 30), (38, 23), (49, 28), (62, 30)])
      ridge(.white.opacity(0.7), [(212, 25), (241, 17), (253, 22), (271, 25)])
      ridge(.white.opacity(0.7), [(125, 46), (144, 39), (158, 39), (165, 33), (196, 46)])
      for (left, top) in [(121, 59), (151, 47), (174, 56)] {
        var bird = Path()
        bird.move(to: CGPoint(x: left, y: top))
        bird.addQuadCurve(
          to: CGPoint(x: left + 8, y: top + 4), control: CGPoint(x: left + 5, y: top - 1))
        bird.addQuadCurve(
          to: CGPoint(x: left + 15, y: top - 2), control: CGPoint(x: left + 9, y: top - 1))
        context.stroke(bird, with: .color(color(0x31517B, 0x31517B)), lineWidth: 2.5)
      }
    }
  }

  private func mountains() {
    ridge(
      color(0xBBAFD0, 0x517CC0),
      [
        (0, 74), (42, 60), (98, 89), (122, 78), (139, 83), (191, 58),
        (209, 64), (234, 47), (304, 75), (304, 105), (0, 105),
      ])
    ridge(
      color(0x959AD1, 0x345C9F),
      [
        (0, 83), (41, 80), (106, 102), (158, 88), (203, 71), (220, 75),
        (258, 60), (304, 57), (304, 105), (0, 105),
      ])
    ridge(
      color(0x6B80C0, 0x264780),
      [
        (304, 54), (272, 63), (253, 76), (228, 80), (204, 93), (149, 105), (304, 105),
      ])
  }

  private func water() {
    gradient(
      [color(0xFFDCC2, 0x8EBDF5), color(0xB6D8F9, 0x5185D4), color(0x729DEA, 0x264F95)],
      from: 105, to: 160)
    for index in 0..<7 {
      let left = (night ? 188 : 66) + index * 13 % 23 - index * 3
      let line = CGRect(x: left, y: 106 + index * 5, width: 45 - index * 4, height: 2)
      context.fill(Path(line), with: .color(.white.opacity(0.6)))
    }
    ridge(color(0x4564A6, 0x163965), [(0, 64), (29, 70), (56, 84), (83, 90), (131, 106), (0, 106)])
    ridge(color(0x4564A6, 0x163965), [(304, 80), (282, 85), (256, 100), (215, 107), (304, 107)])
    ridge(color(0x2F4A88, 0x0D2A52), [(0, 90), (26, 99), (49, 113), (89, 119), (0, 119)])
    ridge(color(0x2F4A88, 0x0D2A52), [(304, 94), (245, 122), (232, 130), (171, 139), (304, 147)])
    let shore = color(0x203769, 0x071933)
    ridge(shore, [(0, 112), (41, 131), (91, 145), (129, 160), (0, 160)])
    ridge(shore, [(304, 92), (284, 117), (256, 133), (200, 147), (163, 160), (304, 160)])
  }
}
