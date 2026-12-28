import SwiftUI

/// Values identify options and must be unique within a group.
public struct MediaOption<Value: Hashable>: Identifiable {
  public let value: Value
  public let title: String
  public let disabled: Bool
  public var id: Value { value }

  public init(_ value: Value, _ title: String, disabled: Bool = false) {
    self.value = value
    self.title = title
    self.disabled = disabled
  }
}

public struct MediaRadioGroup<Value: Hashable>: View {
  private let title: String
  @Binding private var selection: Value
  private let options: [MediaOption<Value>]
  @FocusState private var focus: Value?
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.layoutDirection) private var direction
  @Environment(\.isEnabled) private var enabled

  public init(_ title: String, selection: Binding<Value>, options: [MediaOption<Value>]) {
    self.title = title
    _selection = selection
    self.options = options
  }

  public var body: some View {
    ViewThatFits(in: .horizontal) {
      if !typeSize.isAccessibilitySize {
        HStack(spacing: 18) { choices }.fixedSize(horizontal: true, vertical: false)
      }
      VStack(alignment: .leading, spacing: 2) { choices }
    }
    .accessibilityElement(children: .contain)
    .accessibilityLabel(title)
  }

  private var choices: some View {
    ForEach(options) { option in
      let selected = selection == option.value
      Button {
        selection = option.value
      } label: {
        MediaOptionLabel(selected: selected, radio: true) { Text(option.title) }
      }
      .buttonStyle(MediaCardButtonStyle(focus: .indicator))
      .accessibilityAddTraits(selected ? .isSelected : [])
      .focused($focus, equals: option.value)
      .onKeyPress(keys: [.leftArrow, .rightArrow, .upArrow, .downArrow]) { key in
        guard enabled, !option.disabled,
          key.modifiers.isDisjoint(with: [.command, .control, .shift, .option]),
          let next = neighbor(of: option.value, key: key.key, direction: direction)
        else { return .ignored }
        selection = next
        focus = next
        return .handled
      }.disabled(option.disabled)
    }
  }

  func neighbor(of value: Value, key: KeyEquivalent, direction: LayoutDirection) -> Value? {
    let available = options.filter { !$0.disabled }
    guard let index = available.firstIndex(where: { $0.value == value }) else { return nil }
    let next: Int
    switch key {
    case .leftArrow: next = index + (direction == .leftToRight ? -1 : 1)
    case .rightArrow: next = index + (direction == .leftToRight ? 1 : -1)
    case .upArrow: next = index - 1
    case .downArrow: next = index + 1
    default: return nil
    }
    return available.indices.contains(next) ? available[next].value : nil
  }
}

public struct MediaCheckboxGroup<Value: Hashable>: View {
  private let title: String
  @Binding private var selection: Set<Value>
  private let options: [MediaOption<Value>]
  private let available: Set<Value>?
  private let vertical: Bool
  @Environment(\.dynamicTypeSize) private var typeSize

  public init(
    _ title: String, selection: Binding<Set<Value>>, options: [MediaOption<Value>],
    selectAll: Bool = false, vertical: Bool = false
  ) {
    self.title = title
    _selection = selection
    self.options = options
    available = selectAll ? Set(options.lazy.filter { !$0.disabled }.map(\.value)) : nil
    self.vertical = vertical
  }

  public var body: some View {
    Group {
      if vertical {
        LazyVStack(alignment: .leading, spacing: 2) { items }
      } else {
        ViewThatFits(in: .horizontal) {
          if !typeSize.isAccessibilitySize {
            HStack(spacing: 18) { items }.fixedSize(horizontal: true, vertical: false)
            if options.count >= 4 { pairedRows.fixedSize(horizontal: true, vertical: false) }
          }
          VStack(alignment: .leading, spacing: 2) { items }
        }
      }
    }
    .accessibilityElement(children: .contain)
    .accessibilityLabel(title)
  }

  @ViewBuilder private var all: some View {
    if let available {
      Toggle("全选", isOn: $selection.mediaChecked(available))
        .toggleStyle(MediaCheckboxStyle(isMixed: allState == .mixed))
        .disabled(available.isEmpty)
    }
  }

  @ViewBuilder private var items: some View {
    all
    ForEach(options) { option in item(option) }
  }

  private func item(_ option: MediaOption<Value>) -> some View {
    Toggle(option.title, isOn: $selection.mediaChecked([option.value]))
      .toggleStyle(MediaCheckboxStyle())
      .disabled(option.disabled)
  }

  private var pairedRows: some View {
    VStack(alignment: .leading, spacing: 2) {
      all
      Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 2) {
        ForEach(0..<((options.count + 1) / 2), id: \.self) { row in
          GridRow {
            item(options[row * 2]).frame(minWidth: 112, alignment: .leading)
            if row * 2 + 1 < options.count {
              item(options[row * 2 + 1]).frame(minWidth: 112, alignment: .leading)
            }
          }
        }
      }
    }
  }

  var allState: MediaCheckState {
    guard let available, !selection.isDisjoint(with: available) else { return .unchecked }
    return available.isSubset(of: selection) ? .checked : .mixed
  }
}

enum MediaCheckState: String {
  case unchecked = "未选中"
  case checked = "已选中"
  case mixed = "部分选中"
}

extension Binding {
  /// Only mutate values in this set, preserving disabled and filtered selections.
  @MainActor package func mediaChecked<Element: Hashable>(_ values: Set<Element>) -> Binding<Bool>
  where Value == Set<Element> {
    Binding<Bool>(
      get: { !values.isEmpty && values.isSubset(of: wrappedValue) },
      set: { checked in
        if checked {
          wrappedValue.formUnion(values)
        } else {
          wrappedValue.subtract(values)
        }
      })
  }
}

public struct MediaCheckboxStyle: ToggleStyle {
  private let isMixed: Bool
  @Environment(\.labelsVisibility) private var visibility

  public init(isMixed: Bool = false) { self.isMixed = isMixed }

  public func makeBody(configuration: Configuration) -> some View {
    let state: MediaCheckState =
      isMixed || configuration.isMixed ? .mixed : configuration.isOn ? .checked : .unchecked
    Button {
      configuration.isOn = state != .checked
    } label: {
      MediaOptionLabel(selected: state != .unchecked, mixed: state == .mixed) {
        if visibility != .hidden { configuration.label }
      }.frame(minWidth: MediaMetrics.height)
    }
    .buttonStyle(MediaCardButtonStyle(focus: .indicator))
    .accessibilityRepresentation {
      Toggle(configuration).toggleStyle(.automatic).accessibilityValue(state.rawValue)
    }
  }
}

private struct MediaOptionLabel<Label: View>: View {
  let selected: Bool
  var radio = false
  var mixed = false
  @ViewBuilder let label: () -> Label
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  @Environment(\.isEnabled) private var enabled
  @ScaledMetric private var size: CGFloat = 18
  @State private var hovered = false

  var body: some View {
    let accent = MediaPalette.link(custom, scheme: scheme)
    let shape = RoundedRectangle(
      cornerRadius: radio ? size / 2 : size * 0.27, style: radio ? .circular : .continuous)
    HStack(spacing: 8) {
      shape.fill(selected ? accent : Color.clear)
        .overlay {
          if selected {
            // The linked tint falls back to the scheme's blue for low-contrast custom colors.
            let ink = MediaPalette.ink(for: nil, scheme: scheme)
            if radio {
              Circle().fill(ink).padding(size * 0.28)
            } else {
              Image(systemName: mixed ? "minus" : "checkmark")
                .font(.system(size: size * 0.65, weight: .bold)).foregroundStyle(ink)
            }
          } else {
            shape.strokeBorder(enabled && hovered ? accent : .primary.opacity(0.48), lineWidth: 1.5)
          }
        }
        .frame(width: size, height: size)
        .mediaIndicatorFocus(.outline(radius: radio ? size / 2 : size * 0.27, inset: -3.5))
        .accessibilityHidden(true)
      label().lineLimit(nil).multilineTextAlignment(.leading)
        .fixedSize(horizontal: false, vertical: true)
    }
    .frame(minHeight: MediaMetrics.height)
    .contentShape(Rectangle())
    .onHover { hovered = $0 }
  }
}
