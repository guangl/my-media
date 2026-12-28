import SwiftUI

package enum PlayerMenuPanel: String {
  case episodes = "选集"
  case speed = "播放速度"
  case timer = "定时关闭"

  var width: CGFloat {
    switch self {
    case .episodes: 320
    case .speed: 156
    case .timer: 264
    }
  }
}

/// Reserve space for the whole bar, but center the menu and its opening animation on its button.
struct PlayerMenuPlacement {
  let frame: CGRect
  let opensUp: Bool
  let pivot: UnitPoint

  init(_ panel: PlayerMenuPanel, viewport: CGSize, bar: CGRect, button: CGRect) {
    let inset = min(12, viewport.width / 2)
    let width = min(panel.width, viewport.width - inset * 2)
    let left = max(inset, min(button.midX - width / 2, viewport.width - width - inset))
    let above = bar.minY - 22
    let below = viewport.height - bar.maxY - 22
    opensUp = above >= below
    frame = CGRect(
      x: left, y: opensUp ? 12 : bar.maxY + 10,
      width: width, height: max(0, max(above, below)))
    pivot = UnitPoint(x: min(1, max(0, (button.midX - left) / max(1, width))), y: opensUp ? 1 : 0)
  }
}

private struct PlayerMenuAnchors: PreferenceKey {
  static let defaultValue: [PlayerMenuPanel?: Anchor<CGRect>] = [:]
  static func reduce(
    value: inout [PlayerMenuPanel?: Anchor<CGRect>],
    nextValue: () -> [PlayerMenuPanel?: Anchor<CGRect>]
  ) {
    value.merge(nextValue(), uniquingKeysWith: { _, latest in latest })
  }
}

private struct PlayerMenuBackdrop: Shape {
  let bar: CGRect
  func path(in rect: CGRect) -> Path {
    var path = Path(rect)
    if bar.intersects(rect) { path.addRect(bar.intersection(rect)) }
    return path
  }
}

private struct PlayerMenuBubble: Shape {
  let pivot: UnitPoint

  func path(in rect: CGRect) -> Path {
    let body = Path(roundedRect: rect, cornerRadius: 17, style: .continuous)
    guard rect.width >= 60, rect.height >= 40 else { return body }
    let center = min(rect.maxX - 28, max(rect.minX + 28, rect.minX + pivot.x * rect.width))
    let edge = pivot.y == 1 ? rect.maxY : rect.minY
    let sign: CGFloat = pivot.y == 1 ? 1 : -1
    var tip = Path()
    tip.move(to: CGPoint(x: center - 10, y: edge - sign))
    tip.addQuadCurve(
      to: CGPoint(x: center - 2, y: edge + sign * 6),
      control: CGPoint(x: center - 6, y: edge + sign * 2))
    tip.addQuadCurve(
      to: CGPoint(x: center + 2, y: edge + sign * 6),
      control: CGPoint(x: center, y: edge + sign * 8))
    tip.addQuadCurve(
      to: CGPoint(x: center + 10, y: edge - sign),
      control: CGPoint(x: center + 6, y: edge + sign * 2))
    tip.closeSubpath()
    return body.union(tip)
  }
}

extension View {
  package func playerBarAnchor() -> some View {
    transformAnchorPreference(key: PlayerMenuAnchors.self, value: .bounds) { $0[nil] = $1 }
  }

  /// Attach to the viewport so the menu can extend past the clipped video in a scrolling page.
  package func playerMenus<Menu: View>(
    _ panel: PlayerMenuPanel?, dismiss: (() -> Void)? = nil,
    @ViewBuilder menu: @escaping (PlayerMenuPanel) -> Menu
  ) -> some View {
    modifier(PlayerMenuOverlay(panel: panel, dismiss: dismiss, menu: menu))
  }
}

private struct PlayerMenuOverlay<Menu: View>: ViewModifier {
  let panel: PlayerMenuPanel?
  let dismiss: (() -> Void)?
  let menu: (PlayerMenuPanel) -> Menu
  @Environment(\.accessibilityReduceMotion) private var reduced

  func body(content: Content) -> some View {
    content.overlayPreferenceValue(PlayerMenuAnchors.self) { anchors in
      GeometryReader { proxy in
        if let panel, let bar = anchors[nil] {
          let bounds = proxy[bar]
          let placement = PlayerMenuPlacement(
            panel, viewport: proxy.size, bar: bounds, button: proxy[anchors[panel] ?? bar])
          if let dismiss {
            Color.clear
              .contentShape(PlayerMenuBackdrop(bar: bounds), eoFill: true)
              .onTapGesture(perform: dismiss)
          }
          menu(panel)
            .font(.body).foregroundStyle(.white).tint(.white)
            .environment(\.playerMenuHeight, placement.frame.height)
            .clipShape(.rect(cornerRadius: 17))
            .playerGlass(in: PlayerMenuBubble(pivot: placement.pivot))
            .frame(
              width: placement.frame.width, height: placement.frame.height,
              alignment: placement.opensUp ? .bottom : .top
            )
            .id(panel)
            .transition(.scale(scale: 0.86, anchor: placement.pivot).combined(with: .opacity))
            .position(x: placement.frame.midX, y: placement.frame.midY)
        }
      }
      .animation(reduced ? nil : .smooth(duration: 0.18), value: panel)
    }
    #if os(macOS)
      .onKeyPress(.escape) {
        guard panel != nil, let dismiss else { return .ignored }
        dismiss()
        return .handled
      }
    #endif
  }
}

package struct PlayerMenuButtons: View {
  private let panel: PlayerMenuPanel?
  private let hasEpisodes: Bool
  private let timerActive: Bool
  private let choices: PlaybackRateChoices
  private let toggle: (PlayerMenuPanel) -> Void
  #if os(macOS)
    @FocusState private var focusedTool: PlayerMenuPanel?
  #endif

  package init(
    panel: PlayerMenuPanel?, hasEpisodes: Bool, timerActive: Bool,
    choices: PlaybackRateChoices, toggle: @escaping (PlayerMenuPanel) -> Void
  ) {
    self.panel = panel
    self.hasEpisodes = hasEpisodes
    self.timerActive = timerActive
    self.choices = choices
    self.toggle = toggle
  }

  package var body: some View {
    if hasEpisodes {
      tool(.episodes) { Button("选集", systemImage: "list.bullet") { toggle(.episodes) }.help("选集") }
    }
    tool(.speed) {
      PlaybackRateButton(
        showingSpeed: Binding(get: { panel == .speed }, set: { _ in toggle(.speed) }),
        choices: choices)
    }
    tool(.timer) {
      Button("定时关闭", systemImage: timerActive ? "timer.circle.fill" : "timer") {
        toggle(.timer)
      }.help("定时关闭")
    }
  }

  private func tool(_ item: PlayerMenuPanel, @ViewBuilder button: () -> some View) -> some View {
    button()
      #if os(macOS)
        .focused($focusedTool, equals: item)
        .onChange(of: panel) { _, selection in
          // Keep an existing keyboard focus on the tool whose menu is open.
          if selection == item, focusedTool != nil { focusedTool = item }
        }
      #endif
      .background(.white.opacity(panel == item ? 0.22 : 0), in: Capsule())
      .accessibilityAddTraits(panel == item ? .isSelected : [])
      .anchorPreference(key: PlayerMenuAnchors.self, value: .bounds) { [item: $0] }
  }
}

package struct PlaybackRateButton: View {
  @Binding var showingSpeed: Bool
  let choices: PlaybackRateChoices
  @State private var rateReset = false

  package init(showingSpeed: Binding<Bool>, choices: PlaybackRateChoices) {
    _showingSpeed = showingSpeed
    self.choices = choices
  }

  package var body: some View {
    Button {
      if !rateReset { showingSpeed = true }
      rateReset = false
    } label: {
      Text(choices.current.formatted() + "×").font(.callout.bold()).monospacedDigit()
        .frame(minWidth: 44, minHeight: 36).contentShape(Rectangle())
    }
    .buttonStyle(
      PlayerRateButtonStyle(
        began: { rateReset = false },
        reset: {
          rateReset = true
          choices.select(1)
        })
    )
    .mediaKeyboardFocus(.player)
    .accessibilityLabel("播放速度").accessibilityValue(choices.current.formatted() + "×")
    .accessibilityAction(named: "恢复原速") { choices.select(1) }
    .help("选择播放速度，长按恢复原速")
  }
}

package struct PlaybackRateChoices: View {
  static let rates = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2]
  let current: Double
  let select: (Double) -> Void

  package init(current: Double, select: @escaping (Double) -> Void) {
    self.current = current
    self.select = select
  }

  package var body: some View {
    ForEach(Self.rates, id: \.self) { rate in
      PlayerChoice(title: rate.formatted() + "×", selected: current == rate) {
        select(rate)
      }
    }
  }
}
