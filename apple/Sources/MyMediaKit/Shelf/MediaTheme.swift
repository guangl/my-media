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

typealias CinemaAppearance = MediaAppearance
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
          Image(systemName: "play.fill").foregroundStyle(.tint).offset(x: -4)
          Image(systemName: "play.fill").foregroundStyle(.white.opacity(0.55)).offset(x: 4)
        }.accessibilityHidden(true)
      #endif
      Text(MediaIdentity.name)
    }.font(.title2.bold()).foregroundStyle(.primary)
  }
}

extension View {
  func mediaSheet<Panel: View>(
    isPresented: Binding<Bool>, onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: @escaping () -> Panel
  ) -> some View {
    sheet(isPresented: isPresented, onDismiss: onDismiss) {
      content().mediaSheetBackground()
    }
  }

  func mediaSheet<Item: Identifiable, Panel: View>(
    item: Binding<Item?>, onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: @escaping (Item) -> Panel
  ) -> some View {
    sheet(item: item, onDismiss: onDismiss) { value in
      content(value).mediaSheetBackground()
    }
  }

  func mediaDismissDisabled(_ blocked: Bool) -> some View {
    interactiveDismissDisabled(blocked)
      #if os(macOS)
        .preference(key: SheetDismissBlocked.self, value: blocked)
      #endif
  }

  private func mediaSheetBackground() -> some View {
    #if os(macOS)
      backgroundPreferenceValue(SheetDismissBlocked.self) { blocked in
        SheetBackgroundClick(blocked: blocked)
      }
    #else
      self
    #endif
  }
}

#if os(macOS)
  private struct SheetDismissBlocked: PreferenceKey {
    static let defaultValue = false
    static func reduce(value: inout Bool, nextValue: () -> Bool) {
      value = value || nextValue()
    }
  }

  private struct SheetBackgroundClick: NSViewRepresentable {
    @Environment(\.dismiss) private var dismiss
    let blocked: Bool

    func makeNSView(context: Context) -> Anchor { Anchor() }
    func updateNSView(_ view: Anchor, context: Context) {
      view.closeSheet = blocked ? nil : { dismiss() }
    }
    static func dismantleNSView(_ view: Anchor, coordinator: ()) { view.stop() }

    final class Anchor: NSView {
      var closeSheet: (() -> Void)?
      private var monitor: Any?

      override func hitTest(_ point: NSPoint) -> NSView? { nil }

      func stop() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
      }

      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        stop()
        guard window != nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { [weak self] event in
          guard let self, let sheet = self.window, let parent = sheet.sheetParent,
            parent.attachedSheet === sheet, sheet.attachedSheet == nil,
            let target = event.window
          else { return event }
          // A nested sheet can receive a click over any ancestor, including the main window.
          var root = parent
          var belongs = target === sheet || target === parent
          while let ancestor = root.sheetParent {
            root = ancestor
            belongs = belongs || target === root
          }
          let point = target.convertPoint(toScreen: event.locationInWindow)
          guard belongs, !sheet.frame.contains(point),
            root.frame.contains(point) || parent.frame.contains(point)
          else { return event }
          self.closeSheet?()
          return nil
        }
      }
    }
  }
#endif
