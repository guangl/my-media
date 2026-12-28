import SwiftUI

/// Keep choices in SwiftUI. A native segmented control in a changing List row
/// can recursively rebuild the AppKit accessibility tree.
public struct MediaChoiceGroup<Value: Hashable, Preview: View>: View {
  private let title: String
  @Binding private var selection: Value
  private let options: [(Value, String)]
  private let preview: ((Value) -> Preview)?
  @FocusState private var focus: Value?
  @State private var hover: Value?
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.layoutDirection) private var direction
  @Environment(\.isEnabled) private var enabled

  public init(_ title: String, selection: Binding<Value>, options: [(Value, String)])
  where Preview == EmptyView {
    self.title = title
    _selection = selection
    self.options = options
    preview = nil
  }

  public init(
    _ title: String, selection: Binding<Value>, options: [(Value, String)],
    @ViewBuilder preview: @escaping (Value) -> Preview
  ) {
    self.preview = preview
    self.title = title
    _selection = selection
    self.options = options
  }

  public var body: some View {
    Group {
      if typeSize.isAccessibilitySize {
        stacked
      } else {
        ViewThatFits(in: .horizontal) {
          HStack(spacing: preview == nil ? 3 : 12) { choices(horizontal: true) }
          stacked
        }
      }
    }
    .padding(3)
    .background(.primary.opacity(preview == nil ? 0.07 : 0), in: .rect(cornerRadius: 11))
    .accessibilityElement(children: .contain)
    .accessibilityLabel(title)
  }

  private var stacked: some View {
    VStack(spacing: preview == nil ? 3 : 10) { choices(horizontal: false) }
  }

  private func choices(horizontal: Bool) -> some View {
    ForEach(options, id: \.0) { value, label in
      let selected = selection == value
      let background = Color.primary.opacity(enabled && hover == value ? 0.07 : 0)
      Button {
        selection = value
      } label: {
        if let preview {
          previewLabel(
            label, selected: selected, hovered: enabled && hover == value,
            horizontal: horizontal, image: preview(value))
        } else {
          Text(label)
            .font(.subheadline.weight(selected ? .semibold : .medium))
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: horizontal, vertical: true)
            .padding(.horizontal, 8).padding(.vertical, 4)
            .frame(minWidth: 48, maxWidth: .infinity, minHeight: MediaMetrics.height)
            .foregroundStyle(selected ? MediaPalette.ink(for: custom, scheme: scheme) : .primary)
            .background(
              selected ? MediaPalette.fill(custom, scheme: scheme) : background,
              in: .rect(cornerRadius: 8)
            )
            .overlay {
              if selected {
                RoundedRectangle(cornerRadius: 8)
                  .strokeBorder(MediaPalette.link(custom, scheme: scheme).opacity(0.5))
              }
            }
        }
      }
      .buttonStyle(
        MediaCardButtonStyle(
          focus: preview == nil ? .outline(radius: 8, inset: selected ? -2.5 : 0) : .indicator)
      )
      .onHover { hovering in
        if hovering { hover = value } else if hover == value { hover = nil }
      }
      .accessibilityAddTraits(selected ? .isSelected : [])
      .focused($focus, equals: value)
      .onKeyPress(keys: [.leftArrow, .rightArrow, .upArrow, .downArrow]) { key in
        guard enabled, key.modifiers.isDisjoint(with: [.command, .control, .shift, .option]),
          let next = neighbor(of: value, key: key.key, horizontal: horizontal, direction: direction)
        else { return .ignored }
        selection = next
        focus = next
        return .handled
      }
    }
  }

  private func previewLabel(
    _ label: String, selected: Bool, hovered: Bool, horizontal: Bool, image: Preview
  ) -> some View {
    let accent = MediaPalette.link(custom, scheme: scheme)
    let layout =
      horizontal ? AnyLayout(VStackLayout(spacing: 8)) : AnyLayout(HStackLayout(spacing: 12))
    return layout {
      image
        .clipShape(.rect(cornerRadius: 8))
        .overlay {
          RoundedRectangle(cornerRadius: 10)
            .strokeBorder(
              selected ? accent : Color.secondary.opacity(hovered ? 0.6 : 0.2),
              lineWidth: selected ? 2 : 1
            )
            .padding(selected ? -3 : 0)
        }.frame(maxWidth: horizontal ? .infinity : 90).accessibilityHidden(true)
      HStack(spacing: 5) {
        Image(systemName: selected ? "checkmark.circle.fill" : "circle")
          .accessibilityHidden(true)
        Text(label).fixedSize(horizontal: horizontal, vertical: true)
      }
      #if os(iOS)
        .font((horizontal ? Font.footnote : .subheadline).weight(selected ? .semibold : .regular))
      #else
        .font(.subheadline.weight(selected ? .semibold : .regular))
      #endif
      .foregroundStyle(selected ? accent : .primary.opacity(0.7))
      .mediaIndicatorFocus(.underline)
    }.frame(
      maxWidth: .infinity, minHeight: MediaMetrics.height,
      alignment: horizontal ? .center : .leading)
  }

  func neighbor(of value: Value, key: KeyEquivalent, horizontal: Bool, direction: LayoutDirection)
    -> Value?
  {
    guard let index = options.firstIndex(where: { $0.0 == value }) else { return nil }
    let delta: Int
    switch key {
    case .leftArrow where horizontal: delta = direction == .leftToRight ? -1 : 1
    case .rightArrow where horizontal: delta = direction == .leftToRight ? 1 : -1
    case .upArrow where !horizontal: delta = -1
    case .downArrow where !horizontal: delta = 1
    default: return nil
    }
    let next = index + delta
    return options.indices.contains(next) ? options[next].0 : nil
  }
}
