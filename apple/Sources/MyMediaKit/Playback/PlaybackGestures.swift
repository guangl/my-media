import SwiftUI

struct PlaybackGestures: ViewModifier {
  let model: PlayerModel
  let locked: Bool
  let seconds: Int
  @Binding var volume: Double
  @Binding var dimming: Double
  @Binding var visible: Bool
  @Binding var interaction: Date
  @GestureState private var holding = false
  @State private var adjustment = PlaybackDrag()

  func body(content: Content) -> some View {
    #if os(iOS)
      content.onTapGesture(perform: toggleVisibility)
    #else
      content.overlay { Color.black.opacity(dimming).allowsHitTesting(false) }
        .overlay {
          if let destination = adjustment.destination {
            Text(clockText(destination)).padding().background(.regularMaterial, in: .capsule)
          }
        }
        .onGeometryChange(for: CGSize.self) {
          $0.size
        } action: {
          size = $0
        }
        .onTapGesture(count: 2) { point in
          doubleTap(at: point.x, width: size.width)
        }
        .onTapGesture(perform: toggleVisibility)
        .simultaneousGesture(drag)
        .task(id: holding && !locked) {
          await updateHold(holding)
        }
        .onDisappear {
          if model.temporary { model.setRate(model.speed) }
        }
        .onAppear(perform: installWheel)
        .onChange(of: locked) { controlsLocked = locked }
        .onDisappear {
          if let wheel { NSEvent.removeMonitor(wheel) }
          wheel = nil
        }
        .onHover { hovering = $0 }
        .onContinuousHover { state in
          if case .active = state, !locked {
            visible = true
            interaction = Date()
          }
        }
    #endif
  }

  func doubleTap(at position: CGFloat, width: CGFloat) {
    guard !locked else { return }
    model.seek(model.current + Double(seconds) * (position < width / 2 ? -1 : 1))
  }

  func toggleVisibility() {
    guard !locked else { return }
    interaction = Date()
    visible.toggle()
  }

  func updateHold(_ active: Bool) async {
    guard active && !locked else {
      if model.temporary { model.setRate(model.speed) }
      return
    }
    do { try await Task.sleep(for: .milliseconds(320)) } catch { return }
    if !model.paused { model.setRate(2, boost: true) }
  }

  #if os(macOS)
    private func installWheel() {
      controlsLocked = locked
      wheel = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { event in
        guard hovering, !controlsLocked, event.window?.isKeyWindow == true else { return event }
        volume = min(1, max(0, volume + event.scrollingDeltaY / 100))
        return nil
      }
    }

    @State private var controlsLocked = false
    @State private var wheel: Any?
    @State private var hovering = false
  #endif
  @State private var size = CGSize.zero
  private var drag: some Gesture {
    DragGesture(minimumDistance: 0)
      .updating($holding) { value, state, _ in
        state = abs(value.translation.width) + abs(value.translation.height) < 12
      }
      .onChanged { value in
        guard !locked, let info = model.info else { return }
        adjustment.update(
          .init(translation: value.translation, startX: value.startLocation.x, size: size),
          current: model.current, duration: info.duration, volume: &volume, dimming: &dimming)
      }
      .onEnded { _ in
        if let destination = adjustment.destination, !locked { model.seek(destination) }
        adjustment = PlaybackDrag()
      }
  }
}

struct PlaybackDrag {
  private var original: Double?
  private var startTime: Double?
  private(set) var destination: Double?

  struct Input {
    let translation: CGSize
    let startX: CGFloat
    let size: CGSize
  }

  mutating func update(
    _ input: Input, current: Double, duration: Double,
    volume: inout Double, dimming: inout Double
  ) {
    let delta = input.translation
    let size = input.size
    guard abs(delta.width) + abs(delta.height) >= 12 else { return }
    if original == nil && (destination != nil || abs(delta.width) > abs(delta.height)) {
      if startTime == nil { startTime = current }
      let offset = delta.width / max(1, size.width) * min(180, duration)
      destination = max(0, min(duration, (startTime ?? current) + offset))
    } else if destination == nil {
      let left = input.startX < size.width / 2
      if original == nil { original = left ? dimming : volume }
      let amount = delta.height / max(1, size.height)
      if left {
        dimming = max(0, min(0.85, (original ?? 0) + amount))
      } else {
        volume = max(0, min(1, (original ?? 1) - amount))
      }
    }
  }
}

extension PlayerScreen {
  // Controls disappear after five seconds. Keep their keyboard actions mounted.
  var playbackCommands: some View {
    HStack {
      Button("播放或暂停") { player.pause(!player.paused) }
        .keyboardShortcut(KeyEquivalent(pauseKey.first ?? " "), modifiers: [])
      Button("快退") { player.seek(player.current - Double(skip)) }
        .keyboardShortcut(KeyEquivalent(backKey.first ?? "j"), modifiers: [])
      Button("快进") { player.seek(player.current + Double(skip)) }
        .keyboardShortcut(KeyEquivalent(forwardKey.first ?? "l"), modifiers: [])
      Button("上一集") { if let row = neighbor(-1) { select(row) } }
        .keyboardShortcut(KeyEquivalent(previousKey.first ?? "p"), modifiers: [])
      Button("下一集") { if let row = neighbor(1) { select(row) } }
        .keyboardShortcut(KeyEquivalent(nextKey.first ?? "n"), modifiers: [])
    }.frame(width: 0, height: 0).opacity(0).allowsHitTesting(false).accessibilityHidden(true)
  }

  #if os(macOS)
    var shortcutEditor: some View { ShortcutSettings() }
  #endif
}

#if os(macOS)
  struct ShortcutSettings: View {
    @AppStorage("pauseKey") private var pauseKey = " "
    @AppStorage("previousKey") private var previousKey = "p"
    @AppStorage("nextKey") private var nextKey = "n"
    @AppStorage("backKey") private var backKey = "j"
    @AppStorage("forwardKey") private var forwardKey = "l"

    var body: some View {
      Form {
        shortcut("播放或暂停", key: $pauseKey)
        shortcut("快退", key: $backKey)
        shortcut("快进", key: $forwardKey)
        shortcut("上一集", key: $previousKey)
        shortcut("下一集", key: $nextKey)
        Button("恢复默认快捷键") {
          pauseKey = " "
          backKey = "j"
          forwardKey = "l"
          previousKey = "p"
          nextKey = "n"
        }
      }.navigationTitle("自定义快捷键")
    }

    private func shortcut(_ title: String, key: Binding<String>) -> some View {
      let used = [pauseKey, backKey, forwardKey, previousKey, nextKey]
      let keys = " abcdefghijklmnopqrstuvwxyz0123456789".map { String($0) }
      return Picker(title, selection: key) {
        ForEach(keys, id: \.self) { value in
          Text(value == " " ? "空格" : value.uppercased()).tag(value)
            .disabled(used.contains(value) && key.wrappedValue != value)
        }
      }
    }
  }
#endif
