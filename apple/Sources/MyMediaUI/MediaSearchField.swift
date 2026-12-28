import SwiftUI

/// Bind to the original query and use SwiftUI's onSubmit for explicit searches.
public struct MediaSearchField: View {
  private let prompt: String
  private let icon: String
  @Binding private var text: String
  private let loading: Bool
  private let externalFocus: FocusState<Bool>.Binding?
  @FocusState private var localFocus: Bool
  @Environment(\.isEnabled) private var enabled
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom

  public init(
    _ prompt: String, text: Binding<String>, loading: Bool = false,
    focus: FocusState<Bool>.Binding? = nil, icon: String = "magnifyingglass"
  ) {
    self.prompt = prompt
    self.icon = icon
    _text = text
    self.loading = loading
    externalFocus = focus
  }

  public var body: some View {
    let focus = externalFocus ?? $localFocus
    let active = enabled && focus.wrappedValue
    let accent = MediaPalette.link(custom, scheme: scheme)
    HStack(spacing: 6) {
      Group {
        if loading {
          MediaLoading().controlSize(.small)
        } else {
          Image(systemName: icon)
            .foregroundStyle(active ? accent : .secondary)
            .accessibilityHidden(true)
        }
      }
      .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
      .frame(minWidth: 20)
      .onTapGesture { if enabled { focus.wrappedValue = true } }
      // Keep a single editor mounted while the query or loading state changes.
      TextField(prompt, text: $text)
        .textFieldStyle(.plain).focused(focus).submitLabel(.search)
        #if os(macOS)
          .focusEffectDisabled()
        #endif
        .padding(.vertical, 6)
      if !text.isEmpty {
        Button {
          text = ""
          focus.wrappedValue = true
        } label: {
          Label("清除搜索", systemImage: "xmark.circle.fill")
            .labelStyle(.iconOnly).foregroundStyle(accent)
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            .frame(width: MediaMetrics.inlineHeight, height: MediaMetrics.inlineHeight)
        }
        .buttonStyle(MediaCardButtonStyle(focus: .outline(radius: .infinity)))
      }
    }
    .padding(.leading, 10).padding(.trailing, text.isEmpty ? 10 : 4)
    .frame(minHeight: MediaMetrics.height)
    .mediaFieldSurface(focused: active, radius: 12)
    .tint(accent)
    .opacity(enabled ? 1 : 0.6)
  }
}
