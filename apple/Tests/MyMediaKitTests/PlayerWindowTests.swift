#if os(macOS)
  import AVFoundation
  import AppKit
  import MyMediaUI
  import SwiftUI
  import Testing

  @testable import MediaPlayerCore
  @testable import MyMediaKit

  // Mouse tracking is shared across windows, even when each test owns its NSWindow.
  // Keep a complete press/drag/release sequence together across suspension points.
  @Suite(.serialized, ExclusiveAppKitInput()) @MainActor
  struct PlayerWindowTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_HOLD_VIDEO"] != nil))
    func mouseHoldChangesNativePlaybackAndReleases() async throws {
      let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_HOLD_VIDEO"])
      let client = PlaybackClient(address: "file:///invalid")
      let model = PlayerModel(client: client, downloads: nil)
      model.info = SessionInfo.with { $0.duration = 24 }
      let screen = PlayerScreen(
        client: client, clip: Clip(), episodes: [], mode: "auto", model: model)
      let host = NSHostingView(rootView: screen.playbackSurface.frame(width: 900, height: 500))
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 900, height: 500), styleMask: .borderless,
        backing: .buffered, defer: false)
      window.contentView = host
      window.orderBack(nil)
      defer {
        window.orderOut(nil)
        window.contentView = nil
        model.close()
      }
      model.native.replaceCurrentItem(with: AVPlayerItem(url: URL(fileURLWithPath: path)))
      model.paused = false
      model.setRate(2)
      for _ in 0..<100 where model.native.currentTime().seconds < 0.1 {
        try await Task.sleep(for: .milliseconds(50))
      }
      try #require(model.native.rate == 2 && model.native.currentTime().seconds > 0)
      for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        let event = try #require(
          NSEvent.mouseEvent(
            with: type, location: CGPoint(x: 200, y: 220), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        window.sendEvent(event)
        try await Task.sleep(for: .milliseconds(600))
        let rate: Float = type == .leftMouseDown ? 3 : 2
        #expect(model.native.rate == rate)
        #expect(model.speed == 2 && !model.paused)
        let start = model.native.currentTime().seconds
        let clock = ProcessInfo.processInfo.systemUptime
        try await Task.sleep(for: .milliseconds(400))
        let elapsed = ProcessInfo.processInfo.systemUptime - clock
        let measured = (model.native.currentTime().seconds - start) / elapsed
        #expect(abs(measured - Double(rate)) < 0.3)
      }
    }

    private func hasReturn(_ view: NSView) -> Bool {
      if view is MediaReturnButton.Control { return true }
      for child in view.subviews where hasReturn(child) { return true }
      return false
    }
    private func clickPlayer(_ window: NSWindow, at point: CGPoint, expectingReturn: Bool)
      async throws
    {
      let host = try #require(window.contentView)
      for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        let event = try #require(
          NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        window.sendEvent(event)
      }
      let deadline = ContinuousClock.now + .seconds(3)
      repeat {
        try await Task.sleep(for: .milliseconds(50))
        host.layoutSubtreeIfNeeded()
      } while hasReturn(host) != expectingReturn && ContinuousClock.now < deadline
    }

    @Test func desktopTimerOpensDirectlyAndDismissesWithoutPausing() async throws {
      let client = PlaybackClient(address: "http://127.0.0.1:1")
      let model = PlayerModel(client: client, downloads: nil)
      model.info = SessionInfo.with { $0.duration = 600 }
      model.reviewAt = 0
      let episodes = (1...3).map { index in
        Clip.with {
          $0.id = "fixture-\(index)"
          $0.episode = String(index)
          $0.season = "1"
          $0.series = "潮汐来信"
          $0.playable = true
        }
      }
      let screen = PlayerScreen(
        client: client, clip: episodes[1], episodes: episodes, mode: "auto", model: model)
      let suite = UUID().uuidString
      let defaults = try #require(UserDefaults(suiteName: suite))
      defer { defaults.removePersistentDomain(forName: suite) }
      let host = NSHostingView(
        rootView: screen.frame(width: 900, height: 500).defaultAppStorage(defaults))
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 900, height: 500), styleMask: .borderless,
        backing: .buffered, defer: false)
      window.contentView = host
      window.orderBack(nil)
      defer {
        window.orderOut(nil)
        window.contentView = nil
      }
      try await Task.sleep(for: .milliseconds(300))
      host.layoutSubtreeIfNeeded()
      try #require(hasReturn(host))
      let paused = model.paused
      try await checkPanelSwitching(window, model: model)
      #expect(model.paused == paused)
    }

    private func checkPanelSwitching(_ window: NSWindow, model: PlayerModel) async throws {
      let host = try #require(window.contentView)
      func capture(_ name: String) async throws {
        try await Task.sleep(for: .milliseconds(300))
        guard let folder = ProcessInfo.processInfo.environment["MYMEDIA_PHONE_PANEL_PROOF"] else {
          return
        }
        let image = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: image)
        let data = try #require(image.representation(using: .png, properties: [:]))
        try data.write(to: URL(fileURLWithPath: folder + "/" + name + ".png"))
      }
      try await capture("before")
      for (name, centerX) in [("timer", 691), ("episodes", 609), ("speed", 650)] {
        try await clickPlayer(window, at: CGPoint(x: centerX, y: 46), expectingReturn: false)
        try await capture(name)
        try #require(!hasReturn(host))
      }
      // The fifth speed row is 1.5× above the bar.
      try await clickPlayer(window, at: CGPoint(x: 650, y: 209), expectingReturn: true)
      #expect(model.speed == 1.5)
      try #require(hasReturn(host))
      try await clickPlayer(window, at: CGPoint(x: 609, y: 46), expectingReturn: false)
      try await clickPlayer(window, at: CGPoint(x: 150, y: 220), expectingReturn: true)
      #expect(hasReturn(host))
    }

    @Test func doubleSpeedButtonOpensChoicesAndAcceptsNormalSpeed() async throws {
      var opened = false
      var selected = 2.0
      let choices = PlaybackRateChoices(current: selected) { selected = $0 }
      let button = PlaybackRateButton(
        showingSpeed: Binding(get: { opened }, set: { opened = $0 }), choices: choices)

      func press(_ view: some View, at point: CGPoint, hold: Bool = false) async throws {
        let host = NSHostingView(rootView: view.frame(width: 320, height: 180))
        let window = NSWindow(
          contentRect: NSRect(x: 0, y: 0, width: 320, height: 180), styleMask: .borderless,
          backing: .buffered, defer: false)
        window.contentView = host
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        host.layoutSubtreeIfNeeded()
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
          let event = try #require(
            NSEvent.mouseEvent(
              with: type, location: point, modifierFlags: [],
              timestamp: ProcessInfo.processInfo.systemUptime,
              windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
              pressure: 1))
          window.sendEvent(event)
          if hold && type == .leftMouseDown {
            let deadline = ContinuousClock.now + .seconds(15)
            while selected == 2 && ContinuousClock.now < deadline {
              try await Task.sleep(for: .milliseconds(25))
            }
          }
        }
      }

      try await press(button, at: CGPoint(x: 160, y: 90))
      #expect(opened)
      let list = PlayerOptionsList(title: "播放速度") { choices }
      // Normal speed is the third 34-point row below the 12-point inset.
      try await press(list, at: CGPoint(x: 160, y: 180 - 12 - 2 * 34 - 17))
      #expect(selected == 1)
      opened = false
      selected = 2
      try await press(button, at: CGPoint(x: 160, y: 90), hold: true)
      #expect(!opened && selected == 1)
    }

    @Test func mountedDragsPreviewBeforeReleaseAndRespectLock() async throws {
      let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
      defer { model.close() }
      model.info = SessionInfo.with { $0.duration = 120 }
      model.current = 30
      let bounds = CGRect(x: 0, y: 0, width: 600, height: 300)
      let window = NSWindow(
        contentRect: bounds, styleMask: .borderless, backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      var volume = 0.5
      var dimming = 0.5
      func send(_ type: NSEvent.EventType, _ point: CGPoint) async throws {
        let event = try #require(
          NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
            pressure: 1))
        window.sendEvent(event)
        try await Task.sleep(for: .milliseconds(60))
      }
      for locked in [true, false] {
        let gestures = PlaybackGestures(
          model: model, locked: locked, seconds: 10,
          volume: Binding(get: { volume }, set: { volume = $0 }),
          dimming: Binding(get: { dimming }, set: { dimming = $0 }),
          visible: .constant(true), interaction: .constant(.distantPast))
        let host = NSHostingView(rootView: Color.black.contentShape(Rectangle()).modifier(gestures))
        window.contentView = host
        window.orderFront(nil)
        host.layoutSubtreeIfNeeded()
        try await Task.sleep(for: .milliseconds(120))
        for (start, end) in [
          (CGPoint(x: 50, y: 150), CGPoint(x: 200, y: 150)),
          (CGPoint(x: 50, y: 150), CGPoint(x: 50, y: 225)),
          (CGPoint(x: 550, y: 150), CGPoint(x: 550, y: 225)),
        ] {
          let before = model.current
          try await send(.leftMouseDown, start)
          try await send(.leftMouseDragged, end)
          #expect(model.current == before)
          try await send(.leftMouseUp, end)
        }
        #expect(model.current == (locked ? 30 : 60))
        #expect(dimming == (locked ? 0.5 : 0.25))
        #expect(volume == (locked ? 0.5 : 0.75))
      }

      try await checkRail(window, send: send)
    }

    private func checkRail(
      _ window: NSWindow, send: @MainActor (NSEvent.EventType, CGPoint) async throws -> Void
    ) async throws {
      var scrub = PlayerScrub()
      var seeks: [Double] = []
      let rail = PlayerRail(
        value: 0, limit: 120, label: "进度", step: 10,
        change: { scrub.move(to: $0) },
        commit: {
          if let position = scrub.edit(false, current: 0) { seeks.append(position) }
        })
      let host = NSHostingView(rootView: rail.frame(width: 600, height: 300))
      window.contentView = host
      host.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(120))
      for (position, expected) in [(300.0, 60.0), (599, 120), (1, 0)] {
        let before = seeks.count
        let end = CGPoint(x: position, y: 150)
        try await send(.leftMouseDown, CGPoint(x: 80, y: 150))
        try await send(.leftMouseDragged, end)
        #expect(scrub.dragging && seeks.count == before)
        try await send(.leftMouseUp, end)
        #expect(!scrub.dragging && seeks.count == before + 1)
        #expect(seeks.last == expected)
      }
    }
  }
#endif
