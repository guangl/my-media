import SwiftUI

package struct PhoneControlPressed: PreferenceKey {
  package static let defaultValue = false
  package static func reduce(value: inout Bool, nextValue: () -> Bool) {
    let next = nextValue()
    value = value || next
  }
}

package struct PhonePressFeedback: ViewModifier {
  @Environment(\.accessibilityReduceMotion) private var reduced
  @Environment(\.isEnabled) private var enabled
  package init(pressed: Bool, size: CGFloat = 44) {
    self.pressed = pressed
    self.size = size
  }
  let pressed: Bool
  var size: CGFloat = 44

  package func body(content: Content) -> some View {
    let down = enabled && pressed
    // Keep the hit area fixed while only the label and highlight animate.
    content
      .frame(minWidth: size, minHeight: size)
      .background {
        Capsule().fill(.white.opacity(down ? 0.32 : 0))
          .overlay { Capsule().strokeBorder(.white.opacity(down ? 0.8 : 0), lineWidth: 1.5) }
      }
      .opacity(enabled ? 1 : 0.36)
      .scaleEffect(down && !reduced ? 0.91 : 1)
      .animation(down || reduced ? nil : .easeOut(duration: 0.25), value: down)
      .contentShape(Rectangle())
      .preference(key: PhoneControlPressed.self, value: down)
  }
}

package struct PhonePlayerButtonStyle: ButtonStyle {
  var size: CGFloat = 44

  package init(size: CGFloat = 44) { self.size = size }
  package func makeBody(configuration: Configuration) -> some View {
    configuration.label.modifier(PhonePressFeedback(pressed: configuration.isPressed, size: size))
  }
}

package struct PhoneTimelineTrack: View {
  package init(progress: CGFloat, dragging: Bool) {
    self.progress = progress
    self.dragging = dragging
  }
  let progress: CGFloat
  let dragging: Bool

  package var body: some View {
    Rectangle().fill(.white.opacity(0.42))
      .overlay(alignment: .leading) {
        Rectangle().fill(.white).frame(width: progress)
      }
      .frame(height: dragging ? 9 : 6)
      .clipShape(Capsule())
      .overlay(alignment: .leading) {
        if dragging {
          Circle().fill(.white).frame(width: 15, height: 15).offset(x: progress - 7.5)
        }
      }
  }
}

extension View {
  package func playerGlass<S: Shape>(in shape: S = Capsule()) -> some View {
    glassEffect(.regular, in: shape).environment(\.colorScheme, .dark)
  }
}

extension View {
  package func playbackNotice() -> some View {
    font(.system(size: 14, weight: .semibold, design: .rounded))
      .foregroundStyle(.white).monospacedDigit().lineLimit(1).minimumScaleFactor(0.8)
      .padding(.horizontal, 12).frame(minHeight: 34)
      .playerGlass().allowsHitTesting(false)
  }
}

package struct PlayerRateButtonStyle: ButtonStyle {
  let reset: () -> Void
  let began: () -> Void

  package init(began: @escaping () -> Void, reset: @escaping () -> Void) {
    self.began = began
    self.reset = reset
  }

  package func makeBody(configuration: Configuration) -> some View {
    configuration.label
      #if os(iOS)
        .modifier(PhonePressFeedback(pressed: configuration.isPressed))
      #else
        .modifier(PlayerButtonFeedback(pressed: configuration.isPressed))
      #endif
      .onChange(of: configuration.isPressed) { _, down in
        if down { began() }
      }
      .task(id: configuration.isPressed) {
        guard configuration.isPressed else { return }
        do { try await Task.sleep(for: .milliseconds(450)) } catch { return }
        reset()
      }
  }
}

package struct PlayerDrawer<Content: View>: View {
  private let close: () -> Void
  private let content: Content
  #if os(macOS)
    package static var width: CGFloat { 320 }
  #else
    package static var width: CGFloat { 276 }
  #endif

  package init(close: @escaping () -> Void, @ViewBuilder content: () -> Content) {
    self.close = close
    self.content = content()
  }

  package var body: some View {
    ZStack(alignment: .trailing) {
      Color.clear.ignoresSafeArea().contentShape(Rectangle()).onTapGesture(perform: close)
      menu
        #if os(macOS)
          .padding(24)
        #endif
    }
  }

  package var menu: some View {
    content.frame(maxWidth: Self.width)
      .font(.body).foregroundStyle(.white).tint(.white)
      #if os(macOS)
        .background(.black.opacity(0.32))
        .clipShape(.rect(cornerRadius: 20))
        .playerGlass(in: .rect(cornerRadius: 20))
      #else
        .clipShape(.rect(cornerRadius: 30))
        .playerGlass(in: .rect(cornerRadius: 30))
        .padding(.vertical, 14).padding(.trailing, 8)
      #endif
      .accessibilityAction(.escape, close)
  }
}

package struct PlayerOptionsList<Content: View>: View {
  private let title: String
  private let initialAnchor: UnitPoint
  private let content: Content
  @State private var height: CGFloat?

  package init(title: String, initialAnchor: UnitPoint = .top, @ViewBuilder content: () -> Content)
  {
    self.title = title
    self.initialAnchor = initialAnchor
    self.content = content()
  }

  package var body: some View {
    ScrollView(.vertical) {
      VStack(spacing: 0) { content }
        .padding(.vertical, 12).padding(.horizontal, 8)
        .onGeometryChange(for: CGFloat.self) {
          $0.size.height
        } action: {
          height = $0
        }
    }
    #if os(macOS)
      .frame(maxHeight: min(height ?? .infinity, 364))
    #else
      .frame(maxHeight: height ?? .infinity)
    #endif
    .defaultScrollAnchor(initialAnchor, for: .initialOffset)
    .scrollDisabled(false)
    .scrollBounceBehavior(.basedOnSize)
    .accessibilityLabel(title)
    .accessibilityIdentifier("player.options." + title)
  }
}

package struct PlayerMenuDivider: View {
  package init() {}
  package var body: some View {
    Divider().overlay(.white.opacity(0.12)).padding(.horizontal, 16).padding(.vertical, 9)
  }
}

private struct PlayerMenuButtonStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .background(.white.opacity(configuration.isPressed ? 0.16 : 0), in: .rect(cornerRadius: 16))
  }
}

package struct PlayerChoice: View {
  package static func episodeTitle(number: String, name: String) -> String {
    let label = "第 " + number + " 集"
    return name.isEmpty ? label : label + " · " + name
  }

  private let title: String
  private let selected: Bool
  private let detail: String
  private let titleLines: Int
  private let action: () -> Void

  package init(
    title: String, selected: Bool = false, detail: String = "", titleLines: Int = 2,
    action: @escaping () -> Void
  ) {
    self.title = title
    self.selected = selected
    self.detail = detail
    self.titleLines = titleLines
    self.action = action
  }

  package var body: some View {
    Button(action: action) {
      HStack(spacing: 8) {
        Text(title).lineLimit(titleLines).truncationMode(.tail).multilineTextAlignment(.leading)
        Spacer(minLength: 0)
        if !detail.isEmpty { Text(detail).font(.caption).foregroundStyle(.secondary) }
        if selected { Image(systemName: "checkmark").font(.callout.bold()) }
      }.font(.body)
        #if os(macOS)
          .padding(.horizontal, 12).frame(maxWidth: .infinity, minHeight: 34)
        #else
          .padding(.horizontal, 20).frame(maxWidth: .infinity, minHeight: 44)
        #endif
        .contentShape(Rectangle())
    }.buttonStyle(PlayerMenuButtonStyle()).accessibilityAddTraits(selected ? .isSelected : [])
  }
}

package struct PlayerTimerChoices: View {
  private let minutes: Int?
  private let episodes: Int?
  private let active: Bool
  private let select: (Int?, Int?) -> Void

  package init(minutes: Int?, episodes: Int?, active: Bool, select: @escaping (Int?, Int?) -> Void)
  {
    self.minutes = minutes
    self.episodes = episodes
    self.active = active
    self.select = select
  }

  package var body: some View {
    ForEach((1...10).reversed(), id: \.self) { count in
      PlayerChoice(
        title: count == 1 ? "本集结束后停止" : "再播放 \(count) 集（含本集）",
        selected: episodes == count
      ) { select(nil, count) }
    }
    PlayerMenuDivider()
    ForEach([60, 45, 30, 15], id: \.self) { number in
      PlayerChoice(title: "\(number) 分钟", selected: minutes == number) { select(number, nil) }
    }
    if active {
      PlayerMenuDivider()
      PlayerChoice(title: "取消定时") { select(nil, nil) }
    }
  }
}
