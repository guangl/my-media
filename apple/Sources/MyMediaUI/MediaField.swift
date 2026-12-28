import SwiftUI

extension View {
  /// Apply to an individual text or secure field. Native editing, prompts and submission stay intact.
  public func mediaField() -> some View {
    modifier(MediaFieldStyle())
  }
}

private struct MediaFieldStyle: ViewModifier {
  @FocusState private var focused: Bool
  @Environment(\.isEnabled) private var enabled
  @Environment(\.mediaTint) private var custom
  @Environment(\.colorScheme) private var scheme

  func body(content: Content) -> some View {
    content
      .textFieldStyle(.plain)
      .focused($focused)
      #if os(macOS)
        .focusEffectDisabled()
      #endif
      .padding(.horizontal, 10).padding(.vertical, 6)
      .frame(minHeight: MediaMetrics.height)
      .mediaFieldSurface(focused: focused && enabled, radius: 12)
      .tint(MediaPalette.link(custom, scheme: scheme))
      .opacity(enabled ? 1 : 0.6)
  }
}
