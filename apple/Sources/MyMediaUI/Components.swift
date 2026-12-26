import SwiftUI

#if os(macOS)
  import AppKit

  public struct MediaReturnButton: NSViewRepresentable {
    private let action: () -> Void
    public init(action: @escaping () -> Void) { self.action = action }

    public final class Control: NSButton {
      var invoke: (() -> Void)?
      public override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
      public override var mouseDownCanMoveWindow: Bool { false }
      public override func draw(_ dirtyRect: NSRect) {
        guard isHighlighted else { return }
        NSColor.white.withAlphaComponent(0.32).setFill()
        NSBezierPath(roundedRect: bounds, xRadius: bounds.height / 2, yRadius: bounds.height / 2)
          .fill()
      }
      @objc func activateReturn() { invoke?() }
    }

    public func makeNSView(context: Context) -> Control {
      let button = Control(frame: .zero)
      button.isBordered = false
      button.title = ""
      button.setAccessibilityLabel("返回")
      button.target = button
      button.action = #selector(Control.activateReturn)
      button.invoke = action
      return button
    }
    public func updateNSView(_ button: Control, context: Context) { button.invoke = action }
  }
#endif

public struct LoadingPulse: ViewModifier {
  @Environment(\.accessibilityReduceMotion) private var reduced
  @State private var dim = false
  let enabled: Bool
  public init(enabled: Bool) { self.enabled = enabled }
  public func body(content: Content) -> some View {
    content.opacity(dim && enabled && !reduced ? 0.64 : 1)
      .onAppear {
        guard enabled && !reduced else { return }
        withAnimation(.easeInOut(duration: 0.85).repeatCount(6, autoreverses: true)) {
          dim = true
        }
      }.allowsHitTesting(false)
  }
}

public struct MediaNavigationLabel: View {
  private let title: String
  private let icon: String
  private let selected: Bool
  private let tint: Color
  @State private var hovered = false

  public init(_ title: String, icon: String, selected: Bool, tint: Color) {
    self.title = title
    self.icon = icon
    self.selected = selected
    self.tint = tint
  }

  public var body: some View {
    HStack(spacing: 10) {
      Image(systemName: icon).font(.system(size: 15, weight: .medium))
        .frame(width: 22).foregroundStyle(selected ? tint : .secondary)
        .accessibilityHidden(true)
      Text(title).lineLimit(1).font(.body.weight(selected ? .semibold : .regular))
      Spacer(minLength: 0)
      if selected { Capsule().fill(tint).frame(width: 3, height: 14) }
    }
    .padding(.horizontal, 10).frame(minHeight: 36)
    .background(
      selected ? tint.opacity(0.13) : Color.primary.opacity(hovered ? 0.055 : 0),
      in: .rect(cornerRadius: 10)
    )
    .contentShape(Rectangle()).onHover { hovered = $0 }
  }
}

public struct MediaBadge: View {
  private let title: String
  private let symbol: String?
  private let color: Color

  public init(_ title: String, symbol: String? = nil, color: Color = .black.opacity(0.76)) {
    self.title = title
    self.symbol = symbol
    self.color = color
  }

  public var body: some View {
    HStack(spacing: 4) {
      if let symbol { Image(systemName: symbol).accessibilityHidden(true) }
      Text(title).lineLimit(1).minimumScaleFactor(0.8)
    }.font(.caption.weight(.semibold)).monospacedDigit().foregroundStyle(.white)
      .padding(.horizontal, 7).padding(.vertical, 4)
      .background(color, in: .rect(cornerRadius: 7))
      .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(.white.opacity(0.14)))
      .padding(7)
  }
}

public struct ArtworkFrame<Content: View>: View {
  private let aspect: CGFloat
  private let radius: CGFloat
  private let content: Content
  @State private var hovered = false
  @Environment(\.accessibilityReduceMotion) private var reduced
  public init(aspect: CGFloat, radius: CGFloat, @ViewBuilder content: () -> Content) {
    self.aspect = aspect
    self.radius = radius
    self.content = content()
  }
  public var body: some View {
    let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
    Rectangle().fill(.secondary.opacity(0.09)).aspectRatio(aspect, contentMode: .fit)
      .overlay { content }.clipShape(shape)
      .overlay {
        shape.strokeBorder(
          hovered ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary.opacity(0.09)),
          lineWidth: hovered ? 2 : 1
        ).allowsHitTesting(false)
      }
      .shadow(color: .black.opacity(hovered ? 0.18 : 0.09), radius: 5, y: 3)
      .onHover { hovered = $0 }
      .animation(reduced ? nil : .easeOut(duration: 0.13), value: hovered)
  }
}

public struct MediaSettingRow<Controls: View>: View {
  private let title: String
  private let controls: Controls
  public init(_ title: String, @ViewBuilder controls: () -> Controls) {
    self.title = title
    self.controls = controls()
  }
  public var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack(alignment: .center, spacing: 12) {
        Text(title).fixedSize()
        Spacer(minLength: 0)
        controls.fixedSize()
      }
      VStack(alignment: .leading, spacing: 8) {
        Text(title)
        controls
      }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }
}

public struct MediaHeading: View {
  private let title: String
  public init(_ title: String) { self.title = title }
  public var body: some View {
    Text(title).font(.title2.weight(.bold)).tracking(-0.3)
      .accessibilityAddTraits(.isHeader)
  }
}

#if os(iOS)
  package struct MediaSearchLayout<Content: View>: View {
    let prompt: String
    @Binding var query: String
    @FocusState private var focused: Bool
    let autofocus: Bool
    let recent: [String]
    let clear: () -> Void
    let submit: (String) -> Void
    let content: Content

    package init(
      _ prompt: String, query: Binding<String>, autofocus: Bool = false,
      recent: [String] = [], clear: @escaping () -> Void = {},
      submit: @escaping (String) -> Void = { _ in }, @ViewBuilder content: () -> Content
    ) {
      self.prompt = prompt
      _query = query
      self.autofocus = autofocus
      self.recent = recent
      self.clear = clear
      self.submit = submit
      self.content = content()
    }

    package var body: some View {
      VStack(spacing: 0) {
        HStack(spacing: 8) {
          HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(
              true)
            TextField(prompt, text: $query).focused($focused).textFieldStyle(.plain)
              .submitLabel(.search).onSubmit { finish(query) }
            if !query.isEmpty {
              Button("清除", systemImage: "xmark.circle.fill") {
                query = ""
                focused = true
              }.labelStyle(.iconOnly).buttonStyle(MediaButtonStyle(.inline))
            }
          }.padding(.horizontal, 12).frame(minHeight: 44).mediaFieldSurface(
            focused: focused, radius: 14)
          if focused {
            Button("取消") {
              query = ""
              focused = false
            }.buttonStyle(MediaButtonStyle(.inline)).fixedSize()
          }
        }.padding(.horizontal, MediaPalette.inset).padding(.vertical, 8)
        if focused && query.isEmpty && !recent.isEmpty {
          List {
            ForEach(recent, id: \.self) { term in
              Button(term, systemImage: "clock") { finish(term) }
            }
            Button("清空搜索历史", action: clear)
          }.listStyle(.plain)
        } else {
          content.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }.onAppear { if autofocus { focused = true } }
    }

    private func finish(_ term: String) {
      query = term
      submit(term)
      focused = false
    }
  }
#endif
