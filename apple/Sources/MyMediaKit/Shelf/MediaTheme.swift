import MyMediaUI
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

typealias Cinema = MediaPalette

#if os(macOS)
  private struct PanelTheme: ViewModifier {
    @Environment(\.cinemaStyle) private var style
    @Environment(\.colorScheme) private var system
    func body(content: Content) -> some View {
      let scheme = style.appearance.scheme ?? system
      content.environment(\.colorScheme, scheme).preferredColorScheme(scheme)
        .environment(\.mediaTint, style.tint)
        .tint(style.accent ?? Cinema.tint(scheme))
        .background(Cinema.surface(scheme).ignoresSafeArea())
        .presentationBackground(Cinema.surface(scheme))
    }
  }
#endif

extension View {
  func mediaAppearance(_ style: AppearanceSettings) -> some View {
    environment(\.cinemaStyle, style).environment(\.mediaTint, style.tint)
  }

  func mediaPanelTheme() -> some View {
    #if os(macOS)
      modifier(PanelTheme())
    #else
      self
    #endif
  }
}

public enum MediaIdentity {
  public static let name = "片屿"

  static func errorMessage(_ error: Error) -> String {
    // Legacy servers can include the product name in a localized error.
    // Keep hostnames, paths and protocol identifiers intact.
    error.localizedDescription.replacingOccurrences(
      of: #"(?<![a-zA-Z0-9_./@-])MyMedia(?![a-zA-Z0-9_/-]|[.][a-zA-Z0-9]|://)"#,
      with: name, options: [.regularExpression, .caseInsensitive])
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
      Text(MediaIdentity.name)
    }.font(.title2.bold()).foregroundStyle(.primary)
  }
}
