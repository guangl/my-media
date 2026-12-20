import SwiftUI

struct PlaybackGestures: ViewModifier {
  let model: PlayerModel
  let locked: Bool
  let seconds: Int
  var backward: Int?
  @Binding var volume: Double
  @Binding var dimming: Double
  @Binding var visible: Bool
  @Binding var interaction: Date
  @GestureState private var holding = false
  @State private var adjustment = PlaybackDrag()

  func body(content: Content) -> some View {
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
      #if os(macOS)
        .onAppear(perform: installWheel)
        .onChange(of: locked) { controlsLocked = locked }
        .onDisappear {
          if let wheel { NSEvent.removeMonitor(wheel) }
          wheel = nil
        }
        .onHover { hovering = $0 }
        .onContinuousHover { state in
          if case .active = state, model.scanDirection == 0, !model.temporary {
            let now = Date()
            guard !visible || now.timeIntervalSince(interaction) >= 0.25 else { return }
            visible = true
            interaction = now
          }
        }
      #endif
  }

  func doubleTap(at position: CGFloat, width: CGFloat) {
    guard !locked else { return }
    visible = false
    model.seek(model.current + Double(position < width / 2 ? -(backward ?? seconds) : seconds))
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
    if !model.paused {
      visible = false
      model.setRate(2, boost: true)
    }
  }

  #if os(macOS)
    private func installWheel() {
      controlsLocked = locked
      wheel = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { event in
        guard hovering, abs(event.scrollingDeltaY) > abs(event.scrollingDeltaX), !controlsLocked,
          event.window?.isKeyWindow == true
        else { return event }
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
        #if os(iOS)
          if value.startLocation.x >= size.width / 2,
            abs(value.translation.height) >= 12,
            abs(value.translation.height) > abs(value.translation.width),
            adjustment.destination == nil
          {
            visible = true
            interaction = Date()
            return
          }
        #endif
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
      #if os(macOS)
        PlaybackArrowKeys(model: player, seconds: skip) {
          visible = false
        }.id(revision)
      #endif
      Button("播放或暂停") {
        visible = true
        interaction = Date()
        player.pause(!player.paused)
      }
      .keyboardShortcut(KeyEquivalent(pauseKey.first ?? " "), modifiers: [])
      Button("快退") {
        visible = false
        player.seek(player.current - Double(rewind ?? skip))
      }
      .keyboardShortcut(KeyEquivalent(backKey.first ?? "j"), modifiers: [])
      Button("快进") {
        visible = false
        player.seek(player.current + Double(skip))
      }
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
      Form { fields }.formStyle(.grouped).navigationTitle("自定义快捷键")
    }

    @ViewBuilder var fields: some View {
      Section("播放快捷键") {
        shortcut("播放或暂停", key: $pauseKey)
        shortcut("快退", key: $backKey)
        shortcut("快进", key: $forwardKey)
        shortcut("上一集", key: $previousKey)
        shortcut("下一集", key: $nextKey)
      }
      Section {
        Button {
          pauseKey = " "
          backKey = "j"
          forwardKey = "l"
          previousKey = "p"
          nextKey = "n"
        } label: {
          Text("恢复默认快捷键").foregroundStyle(.tint)
            .frame(maxWidth: .infinity, minHeight: 36).contentShape(Rectangle())
        }.buttonStyle(.plain)
      }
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

#if os(macOS)
  @MainActor final class PlaybackScan {
    let model: PlayerModel
    private var timer: Task<Void, Never>?
    private var direction = 0
    private var wasPaused = false
    init(_ model: PlayerModel) { self.model = model }

    private var pressedAt = 0.0
    private static let threshold = 0.32

    func press(_ sign: Int, at timestamp: Double) {
      guard direction != sign else { return }
      cancel()
      direction = sign
      pressedAt = timestamp
      let delay = max(0, timestamp + Self.threshold - ProcessInfo.processInfo.systemUptime)
      timer = Task { [weak self] in
        do { try await Task.sleep(for: .seconds(delay)) } catch { return }
        self?.begin()
      }
    }

    func begin() {
      guard direction != 0, model.scanDirection == 0, !model.finished, !model.ended else { return }
      timer?.cancel()
      wasPaused = model.paused
      model.scanDirection = direction
      if direction > 0 {
        model.pause(false)
      } else {
        if !wasPaused { model.pause(true) }
        // Reverse playback isn't supported by every stream. Use wall time to avoid drift.
        let origin = model.current
        let start = pressedAt + Self.threshold
        timer = Task { [weak model] in
          while !Task.isCancelled, let model, !model.finished {
            let target = origin - 2 * max(0, ProcessInfo.processInfo.systemUptime - start)
            model.seek(max(0, target))
            if target <= 0 { break }
            do { try await Task.sleep(for: .milliseconds(125)) } catch { return }
          }
        }
      }
    }

    func release(_ sign: Int, seconds: Int, at timestamp: Double) {
      guard direction == sign else { return }
      if model.scanDirection == 0 && !model.finished {
        let held = timestamp - pressedAt
        let distance = held < Self.threshold ? Double(seconds) : 2 * (held - Self.threshold)
        model.seek(model.current + Double(sign) * distance)
      }
      cancel()
    }

    func cancel() {
      timer?.cancel()
      timer = nil
      direction = 0
      guard model.scanDirection != 0 else { return }
      model.scanDirection = 0
      if !model.finished && !model.ended { model.pause(wasPaused) }
    }
  }

  private struct PlaybackArrowKeys: NSViewRepresentable {
    let model: PlayerModel
    let seconds: Int
    let onSeek: () -> Void

    final class Monitor: NSView {
      var token: Any?
      var scan: PlaybackScan?
      var seconds = 10
      var onSeek: (() -> Void)?
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        stop()
        guard let window else { return }
        NotificationCenter.default.addObserver(
          self, selector: #selector(cancelScan),
          name: NSWindow.didResignKeyNotification, object: window)
        let events: NSEvent.EventTypeMask = [.keyDown, .keyUp]
        token = NSEvent.addLocalMonitorForEvents(matching: events) { [weak self] event in
          guard let self, let window = self.window, event.window === window,
            window.isKeyWindow, event.keyCode == 123 || event.keyCode == 124
          else { return event }
          let sign = event.keyCode == 123 ? -1 : 1
          if event.type == .keyUp {
            self.scan?.release(sign, seconds: self.seconds, at: event.timestamp)
            return event
          }
          guard event.modifierFlags.isDisjoint(with: [.command, .control, .option, .shift]),
            !(window.firstResponder is NSTextView)
          else { return event }
          if !event.isARepeat {
            self.onSeek?()
            self.scan?.press(sign, at: event.timestamp)
          }
          return nil
        }
      }
      @objc func cancelScan() { scan?.cancel() }
      func stop() {
        cancelScan()
        NotificationCenter.default.removeObserver(
          self, name: NSWindow.didResignKeyNotification, object: nil)
        if let token { NSEvent.removeMonitor(token) }
        token = nil
      }
    }
    func makeNSView(context: Context) -> Monitor {
      let view = Monitor()
      view.scan = PlaybackScan(model)
      return view
    }
    func updateNSView(_ view: Monitor, context: Context) {
      view.seconds = seconds
      view.onSeek = onSeek
    }
    static func dismantleNSView(_ view: Monitor, coordinator: ()) { view.stop() }
  }
#endif
