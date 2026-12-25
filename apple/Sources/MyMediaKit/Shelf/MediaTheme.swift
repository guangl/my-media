import SwiftUI

#if os(macOS)
  import AppKit
#endif

#if os(macOS)
  struct WindowAppearance: NSViewRepresentable {
    let selection: CinemaAppearance

    final class Anchor: NSView {
      var selection = CinemaAppearance.system {
        didSet { apply() }
      }

      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        apply()
      }

      private func apply() {
        guard let window else { return }
        let name: NSAppearance.Name? =
          switch selection {
          case .light: .aqua
          case .dark: .darkAqua
          case .system: nil
          }
        if window.appearance?.name != name {
          window.appearance = name.flatMap { NSAppearance(named: $0) }
        }
      }
    }

    func makeNSView(context: Context) -> Anchor { Anchor() }
    func updateNSView(_ view: Anchor, context: Context) { view.selection = selection }
    static func dismantleNSView(_ view: Anchor, coordinator: ()) { view.window?.appearance = nil }
  }
#endif

enum CinemaAppearance: String, CaseIterable, Codable {
  case dark = "深色"
  case light = "浅色"
  case system = "跟随系统"
  var scheme: ColorScheme? {
    switch self {
    case .dark: return .dark
    case .light: return .light
    case .system: return nil
    }
  }
}

enum Cinema {
  static let background = Color(red: 0.043, green: 0.059, blue: 0.078)
  static let accent = Color(red: 0.56, green: 0.93, blue: 0.85)
  #if os(macOS)
    static let inset: CGFloat = 36
  #else
    static let inset: CGFloat = 20
  #endif
  static func surface(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? background : Color(red: 0.976, green: 0.976, blue: 0.985)
  }
  static func tint(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? accent : Color(red: 0, green: 0.4, blue: 0.34)
  }
}

extension AppearanceSettings {
  func accentInk(_ scheme: ColorScheme) -> Color {
    guard let tint, tint.count == 3 else { return scheme == .dark ? .black : .white }
    let linear = tint.map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
    let luminance = linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722
    return luminance > 0.179 ? .black : .white
  }
}

#if os(macOS)
  struct PanelCloseButton: View {
    let title: String
    let close: () -> Void

    var body: some View {
      Button(action: close) {
        Label(title, systemImage: "xmark").labelStyle(.iconOnly)
          .font(.system(size: 12, weight: .semibold))
          .frame(width: 28, height: 28).background(.primary.opacity(0.07), in: Circle())
          .contentShape(Circle())
      }.buttonStyle(.plain).keyboardShortcut(.cancelAction).help(title)
    }
  }

  private struct PanelTheme: ViewModifier {
    @Environment(\.cinemaStyle) private var style
    @Environment(\.colorScheme) private var system
    func body(content: Content) -> some View {
      let scheme = style.appearance.scheme ?? system
      content.preferredColorScheme(scheme)
        .tint(style.accent ?? Cinema.tint(scheme))
        .background(Cinema.surface(scheme).ignoresSafeArea())
        .presentationBackground(Cinema.surface(scheme))
    }
  }
#endif

extension View {
  #if os(macOS)
    // Keep the preferred size on roomy screens and allow native sheets to resize.
    func mediaPanelSize(_ width: CGFloat, _ height: CGFloat, minimum: CGFloat = 380) -> some View {
      frame(
        minWidth: minimum, idealWidth: width, maxWidth: .infinity,
        minHeight: min(height, 320), idealHeight: height, maxHeight: .infinity)
    }
  #endif

  func mediaPanelTheme() -> some View {
    #if os(macOS)
      modifier(PanelTheme())
    #else
      self
    #endif
  }
}

struct MediaBrand: View {
  var body: some View {
    HStack(spacing: 7) {
      #if os(macOS)
        ZStack {
          Image(systemName: "play.fill").foregroundStyle(Cinema.accent).offset(x: -4)
          Image(systemName: "play.fill").foregroundStyle(.white.opacity(0.55)).offset(x: 4)
        }.accessibilityHidden(true)
      #endif
      Text("MyMedia").kerning(-0.7)
    }.font(.title2.bold()).foregroundStyle(.primary)
  }
}
