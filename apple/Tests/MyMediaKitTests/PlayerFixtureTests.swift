#if os(macOS)
  import AVKit
  import MyMediaUI
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Test @MainActor func serverControlsPlaybackCacheBudget() {
    let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
    var session = SessionInfo()
    session.playbackCacheMode = "disk"
    session.playbackCacheMib = 256
    model.applyCachePolicy(session, preload: true)
    #expect(model.limit == 32 && model.cache == "disk")
    model.applyCachePolicy(session, preload: false)
    #expect(model.limit == 256 && model.cache == "disk")
    for mode in ["memory", "hybrid"] {
      session.playbackCacheMode = mode
      session.playbackCacheMib = 16
      model.applyCachePolicy(session, preload: true)
      #expect(model.limit == 16 && model.cache == mode)
    }
    session.playbackCacheMib = .max
    model.applyCachePolicy(session, preload: false)
    #expect(model.limit == 128 && model.cache == "memory")
    model.applyCachePolicy(SessionInfo(), preload: false)
    #expect(model.limit == 128 && model.cache == "memory")
  }

  @MainActor private final class Visibility { var hidden = false }
  private struct Fixture: View {
    let visibility: Visibility
    let screen: PlayerScreen
    @State private var active = false
    @State private var play = false
    var body: some View {
      NavigationSplitView(columnVisibility: .constant(active ? .detailOnly : .all)) {
        Text("资料库")
      } detail: {
        NavigationStack {
          Text("详情").navigationDestination(isPresented: $play) { screen }
        }
      }.navigationSplitViewStyle(.balanced).environment(\.playerActive, $active).task {
        play = true
      }
      .onChange(of: active) { _, value in visibility.hidden = value }
    }
  }
  @Test(
    .serialized, .enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_FIXTURE"] != nil),
    arguments: [false, true])
  @MainActor func nativePlayerWindowControls(titled: Bool) async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_FIXTURE"])
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    model.reviewAt = 0
    model.info = SessionInfo.with { $0.duration = 40 }
    model.native.replaceCurrentItem(with: AVPlayerItem(url: URL(fileURLWithPath: path)))
    let clip = Clip.with {
      $0.id = "fixture"
      $0.title = "穿越星海的旅行者"
      $0.season = "1"
      $0.episode = "2"
      $0.playable = true
    }
    var neighbor = clip
    neighbor.id = "previous"
    neighbor.episode = "1"
    model.skips.plan = EpisodeSkips(
      revision: 1, duration: 40, segments: [.init(kind: "op", start: 0, end: 16, action: "manual")])
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: [neighbor, clip], mode: "auto", model: model)
    // Swift Testing has no foreground app to make this window key.
    final class FixtureWindow: NSWindow {
      override var isKeyWindow: Bool { true }
    }
    let window = FixtureWindow(
      contentRect: NSRect(x: 0, y: 0, width: 960, height: 540),
      styleMask: titled ? [.titled, .fullSizeContentView, .resizable] : [.borderless, .resizable],
      backing: .buffered,
      defer: false)
    window.isReleasedWhenClosed = false
    window.title = "MyMedia Player Fixture"

    let visibility = Visibility()

    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    window.contentView = NSHostingView(
      rootView: Fixture(visibility: visibility, screen: screen).defaultAppStorage(defaults))
    window.center()
    window.makeKeyAndOrderFront(nil)
    defer {
      window.close()
      model.close()
    }
    try await Task.sleep(for: .seconds(2))
    #expect(visibility.hidden)
    try await verifyControls(
      window, visibility: visibility, model: model, defaults: defaults, titled: titled)
  }

  @MainActor private func verifyControls(
    _ window: NSWindow, visibility: Visibility, model: PlayerModel, defaults: UserDefaults,
    titled: Bool
  ) async throws {
    func returnControl(_ view: NSView) -> MediaReturnButton.Control? {
      if let button = view as? MediaReturnButton.Control { return button }
      for child in view.subviews {
        if let button = returnControl(child) { return button }
      }
      return nil
    }
    let content = try #require(window.contentView)
    let button = try #require(returnControl(content))
    let rect = button.convert(button.bounds, to: nil)
    #expect(rect.maxY <= window.contentLayoutRect.maxY)
    #expect(rect.height >= 40)
    let root = try #require(content.superview)
    // Hit-test from the window frame so title bar overlap fails the test too.
    for horizontal in [rect.minX + 12, rect.midX, rect.maxX - 12] {
      for vertical in [rect.minY + 8, rect.midY, rect.maxY - 8] {
        let hit = root.hitTest(NSPoint(x: horizontal, y: vertical))
        let matched = hit === button
        try #require(
          matched, "Unexpected hit at \(horizontal), \(vertical): \(String(describing: hit))")
      }
    }
    try await checkDrag(window, defaults: defaults)
    if !titled {
      try await checkArrowKeys(window, model: model)
      return
    }
    button.performClick(nil)
    try await Task.sleep(for: .milliseconds(500))
    #expect(!visibility.hidden)
    #expect(returnControl(content) == nil)
  }

  @MainActor private func checkDrag(_ window: NSWindow, defaults: UserDefaults) async throws {
    if ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_DRAG"] != nil {
      let key = "playerBar.vertical"
      func mouse(_ type: NSEvent.EventType, y vertical: CGFloat) {
        let event = NSEvent.mouseEvent(
          with: type, location: CGPoint(x: 480, y: vertical), modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
        if let event { window.sendEvent(event) } else { Issue.record("Missing mouse event") }
      }
      mouse(.leftMouseDown, y: 96)
      mouse(.leftMouseDragged, y: 120)
      mouse(.leftMouseDragged, y: 256)
      mouse(.leftMouseUp, y: 256)
      try await Task.sleep(for: .milliseconds(200))
      let height = try #require(defaults.object(forKey: key) as? Double)
      #expect(height > 0.4 && height < 0.7)
    }
    if let output = ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_SNAPSHOT"] {
      try String(window.windowNumber).write(toFile: output, atomically: true, encoding: .utf8)
      try await Task.sleep(for: .milliseconds(550))
    }
  }

  @MainActor private func checkArrowKeys(_ window: NSWindow, model: PlayerModel) async throws {
    #expect(model.native.currentItem?.status == .readyToPlay)
    if AVPictureInPictureController.isPictureInPictureSupported() { #expect(model.floating != nil) }
    func arrow(_ code: UInt16, down: Bool) throws {
      let value = code == 124 ? "\u{f703}" : "\u{f702}"
      let event = try #require(
        NSEvent.keyEvent(
          with: down ? .keyDown : .keyUp, location: .zero,
          modifierFlags: [.function, .numericPad], timestamp: ProcessInfo.processInfo.systemUptime,
          windowNumber: window.windowNumber, context: nil, characters: value,
          charactersIgnoringModifiers: value, isARepeat: false, keyCode: code))
      NSApp.sendEvent(event)
    }
    try arrow(124, down: true)
    try arrow(124, down: false)
    try await Task.sleep(for: .milliseconds(450))
    #expect(model.current > 0)
    let position = model.current
    try arrow(123, down: true)
    try await Task.sleep(for: .milliseconds(660))
    #expect(model.scanDirection == -1)
    try arrow(123, down: false)
    #expect(model.scanDirection == 0 && model.paused && model.current < position)
    try arrow(124, down: true)
    try await Task.sleep(for: .milliseconds(560))
    #expect(model.actualSpeed == 2 && !model.paused)
    try arrow(124, down: false)
    #expect(model.scanDirection == 0 && model.paused)
  }

  @Test func barPlacementRetainsRelativePositionAndClampsToWindow() {
    let bar = CGSize(width: 640, height: 84)
    let bounds = ControlBarPlacement(canvas: CGSize(width: 960, height: 484), bar: bar)
    let bottom = CGPoint(x: 0.5, y: 1)
    #expect(bounds.position(anchor: bottom, translation: .zero) == CGPoint(x: 160, y: 400))
    let middle = bounds.anchor(after: CGSize(width: 80, height: -200), from: bottom)
    #expect(middle == CGPoint(x: 0.75, y: 0.5))
    let smaller = ControlBarPlacement(canvas: CGSize(width: 640, height: 284), bar: bar)
    #expect(smaller.position(anchor: middle, translation: .zero) == CGPoint(x: 0, y: 100))
    #expect(
      smaller.anchor(after: CGSize(width: 90, height: -500), from: middle) == CGPoint(x: 0.75, y: 0)
    )
    #expect(
      bounds.anchor(after: CGSize(width: -800, height: 900), from: middle) == CGPoint(x: 0, y: 1))
  }
#endif
