import SwiftUI

/// Short filters with either one required selection or a set of independent selections.
public struct MediaFilterChips<Value: Hashable>: View {
  private let title: String
  private let options: [MediaOption<Value>]
  private let multiple: Bool
  @Binding private var selected: Set<Value>
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  @Environment(\.isEnabled) private var enabled
  @State private var hover: Value?
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var widthClass
    @Environment(\.dynamicTypeSize) private var typeSize
    private var compact: Bool { widthClass == .compact && typeSize <= .large }
  #else
    private let compact = false
  #endif

  public init(_ title: String, selection: Binding<Value>, options: [MediaOption<Value>]) {
    self.title = title
    self.options = options
    multiple = false
    _selected = Binding(
      get: { [selection.wrappedValue] },
      set: { if let value = $0.first { selection.wrappedValue = value } })
  }

  public init(_ title: String, selections: Binding<Set<Value>>, options: [MediaOption<Value>]) {
    self.title = title
    self.options = options
    multiple = true
    _selected = selections
  }

  func choose(_ option: MediaOption<Value>) {
    guard !option.disabled else { return }
    if multiple {
      if selected.contains(option.value) {
        selected.remove(option.value)
      } else {
        selected.insert(option.value)
      }
    } else if !selected.contains(option.value) {
      selected = [option.value]
    }
  }

  public var body: some View {
    let padding: CGFloat = compact ? 15 : 20
    let mark: CGFloat = compact ? 12 : 15
    let gap: CGFloat = compact ? 4 : 5
    let radius = MediaMetrics.height / 2
    let surface = RoundedRectangle(cornerRadius: radius, style: .circular)
    ChipFlow {
      ForEach(options) { option in
        let active = selected.contains(option.value)
        let highlighted = hover == option.value && !option.disabled && enabled
        let background =
          active
          ? MediaPalette.fill(custom, scheme: scheme)
          : Color.primary.opacity(highlighted ? 0.12 : 0.065)
        Button {
          choose(option)
        } label: {
          HStack(spacing: gap) {
            if active {
              Image(systemName: "checkmark").font(.caption.weight(.bold))
                .dynamicTypeSize(...DynamicTypeSize.xLarge)
                .frame(width: mark).accessibilityHidden(true)
            }
            Text(option.title).multilineTextAlignment(.center)
              .fixedSize(horizontal: false, vertical: true)
          }
          .font(.subheadline.weight(.medium))
          // Reserve the check and gap without shifting or reflowing adjacent chips.
          .padding(.horizontal, active ? padding - (mark + gap) / 2 : padding)
          .padding(.vertical, 5)
          .frame(minWidth: MediaMetrics.height, minHeight: MediaMetrics.height)
          .foregroundStyle(active ? MediaPalette.ink(for: custom, scheme: scheme) : .primary)
          .background(background, in: surface)
          .overlay {
            if highlighted { surface.strokeBorder(.primary.opacity(0.18)) }
          }
        }
        .buttonStyle(MediaCardButtonStyle(focus: .outline(radius: radius, inset: -3)))
        .accessibilityAddTraits(active ? .isSelected : [])
        .disabled(option.disabled)
        .onHover { over in
          if over { hover = option.value } else if hover == option.value { hover = nil }
        }
      }
    }
    .accessibilityElement(children: .contain)
    .accessibilityLabel(title)
  }
}

/// A wrapping layout keeps short filters together without scrolling the containing form.
struct ChipFlow: Layout {
  private let spacing: CGFloat = 9

  func frames(for sizes: [CGSize], width: CGFloat) -> [CGRect] {
    var next = CGPoint.zero
    var bottom: CGFloat = 0
    return sizes.map { size in
      if next.x > 0 && next.x + size.width > width {
        next = CGPoint(x: 0, y: bottom + spacing)
      }
      let frame = CGRect(origin: next, size: size)
      next.x = frame.maxX + spacing
      bottom = max(bottom, frame.maxY)
      return frame
    }
  }

  private func layout(_ views: Subviews, width: CGFloat?) -> [CGRect] {
    let proposal = ProposedViewSize(width: width, height: nil)
    return frames(for: views.map { $0.sizeThatFits(proposal) }, width: width ?? .infinity)
  }

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    layout(subviews, width: proposal.width).reduce(CGRect.zero) { $0.union($1) }.size
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    for (view, frame) in zip(subviews, layout(subviews, width: bounds.width)) {
      let origin = CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY)
      view.place(at: origin, anchor: .topLeading, proposal: ProposedViewSize(frame.size))
    }
  }
}
