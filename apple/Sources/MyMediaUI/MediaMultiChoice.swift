import SwiftUI

/// Selection changes immediately. A search narrows the scope of both bulk actions.
public struct MediaMultiChoice<Value: Hashable>: View {
  private let title: String
  @Binding private var selection: Set<Value>
  private let options: [MediaOption<Value>]
  @Environment(\.labelsVisibility) private var visibility
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  @State private var presented = false
  @State private var hovered = false
  @FocusState private var focused: Bool

  public init(_ title: String, selection: Binding<Set<Value>>, options: [MediaOption<Value>]) {
    self.title = title
    _selection = selection
    self.options = options
  }

  var summary: String {
    guard !selection.isEmpty else { return "请选择" }
    let names = options.lazy.filter { selection.contains($0.value) }.prefix(2).map(\.title)
    guard !names.isEmpty else { return "已选 \(selection.count) 项" }
    let text = names.joined(separator: "、")
    return names.count < selection.count ? "\(text) 等 \(selection.count) 项" : text
  }

  public var body: some View {
    if visibility == .hidden {
      trigger
    } else {
      MediaSettingRow(title) { trigger }
    }
  }

  private var trigger: some View {
    let accent = MediaPalette.link(custom, scheme: scheme)
    let label = summary
    return Button {
      presented = true
    } label: {
      HStack(spacing: 8) {
        ViewThatFits(in: .horizontal) {
          Text(label).fixedSize()
          Text("已选 \(selection.count) 项").lineLimit(1)
        }.foregroundStyle(selection.isEmpty ? Color.secondary : .primary)
        Spacer(minLength: 0)
        Image(systemName: presented ? "chevron.up" : "chevron.down")
          .font(.caption.bold()).foregroundStyle(accent)
      }
      .padding(.horizontal, 12)
      .frame(idealWidth: 228, maxWidth: .infinity, minHeight: MediaMetrics.height)
      .mediaFieldSurface(focused: focused || presented)
      .background(accent.opacity(hovered ? 0.06 : 0), in: .rect(cornerRadius: 9))
    }
    .buttonStyle(MediaCardButtonStyle(focus: .indicator)).tint(accent).focused($focused)
    #if os(macOS)
      .onHover { hovered = $0 }
    #endif
    .accessibilityLabel(title).accessibilityValue(selection.isEmpty ? "尚未选择" : label)
    .accessibilityHint("搜索并选择多项")
    .popover(isPresented: $presented) {
      MediaMultiChoicePanel(title: title, selection: $selection, options: options)
        .labelsVisibility(.visible)
        #if os(macOS)
          .frame(width: 340, height: 360)
        #else
          .frame(idealWidth: 360, idealHeight: 420)
          .presentationDetents([.medium, .large])
          .presentationDragIndicator(.visible)
        #endif
    }
  }
}

struct MediaChoiceResults<Value: Hashable> {
  let options: [MediaOption<Value>]
  let available: Set<Value>
  let filtered: Bool

  init(_ options: [MediaOption<Value>], query: String) {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    filtered = !term.isEmpty
    self.options = filtered ? options.filter { $0.title.localizedStandardContains(term) } : options
    available = Set(self.options.lazy.filter { !$0.disabled }.map(\.value))
  }
}

struct MediaMultiChoicePanel<Value: Hashable>: View {
  let title: String
  @Binding var selection: Set<Value>
  let options: [MediaOption<Value>]
  @Environment(\.dismiss) private var dismiss
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  @State private var query = ""
  @FocusState private var searching: Bool

  var body: some View {
    let results = MediaChoiceResults(options, query: query)
    VStack(spacing: 8) {
      HStack {
        Text(title).mediaSectionTitle().lineLimit(2)
        Spacer()
        Button("完成") { dismiss() }
          .buttonStyle(MediaButtonStyle(.inline)).keyboardShortcut(.cancelAction)
      }
      search
      actions(results)
      Divider()
      if results.options.isEmpty {
        MediaInlineState(results.filtered ? "没有匹配的选项" : "暂无选项", icon: "magnifyingglass")
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        ScrollView {
          MediaCheckboxGroup(title, selection: $selection, options: results.options, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .id(query)
        .scrollDismissesKeyboard(.interactively)
      }
    }
    .padding(MediaMetrics.inset)
    .tint(MediaPalette.link(custom, scheme: scheme))
    #if os(macOS)
      .onAppear { searching = true }
    #endif
  }

  private var search: some View {
    HStack(spacing: 8) {
      Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
      TextField("搜索" + title, text: $query)
        .textFieldStyle(.plain).focused($searching).submitLabel(.search)
        #if os(macOS)
          .focusEffectDisabled()
        #endif
        .autocorrectionDisabled()
      if !query.isEmpty {
        Button("清除搜索", systemImage: "xmark.circle.fill") {
          query = ""
          searching = true
        }.labelStyle(.iconOnly).buttonStyle(MediaButtonStyle(.inline))
      }
    }
    .padding(.horizontal, 10)
    .frame(minHeight: MediaMetrics.height)
    .mediaFieldSurface(focused: searching)
  }

  private func actions(_ results: MediaChoiceResults<Value>) -> some View {
    let checked = $selection.mediaChecked(results.available)
    return HStack(spacing: 14) {
      Text("已选 \(selection.count) 项").font(.callout).monospacedDigit().foregroundStyle(.secondary)
      Spacer(minLength: 0)
      Button(results.filtered ? "全选结果" : "全选") { checked.wrappedValue = true }
        .disabled(results.available.isSubset(of: selection))
      Button(results.filtered ? "清空结果" : "清空") { checked.wrappedValue = false }
        .disabled(results.available.isDisjoint(with: selection))
    }.buttonStyle(MediaButtonStyle(.inline))
  }
}
