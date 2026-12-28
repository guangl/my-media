#if os(macOS)
  import AVKit
  import AppKit
  import Foundation
  import MyMediaUI
  import SwiftUI
  import Testing

  @testable import MediaPlayerCore
  @testable import MyMediaKit

  @Test @MainActor func doubleSpeedButtonOpensChoicesAndAcceptsNormalSpeed() async throws {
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

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BUFFER_ITEM"] != nil))
  @MainActor func livePlaybackDirectBufferVerifiesSamplesBeforeReportingTime() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let session = try await client.start(try #require(env["MYMEDIA_BUFFER_ITEM"]), engine: "apple")
    let buffer = DirectBuffer(
      origin: try client.mediaURL(session), duration: session.duration, capacity: 2 << 20,
      mode: "disk")
    defer { buffer.stop() }
    let asset = buffer.item().asset
    let tracks = try await asset.loadTracks(withMediaType: .video)
    try #require(!tracks.isEmpty)
    // No player is attached. Only bytes fetched by the loader can contribute to this window.
    _ = try await buffer.fetch(0)
    let partial = buffer.update(time: 0, seconds: 300, native: 0, playing: true)
    #expect(partial < 300)
    await buffer.prefetch?.value
    buffer.promote(capacity: 64 << 20)
    #expect(buffer.capacity == 64 << 20)
    var verified = 0.0
    for _ in 0..<30 {
      buffer.suspend()
      verified = buffer.update(time: 0, seconds: 300, native: 0, playing: true)
      if verified >= 300 { break }
      await buffer.prefetch?.value
      try await Task.sleep(for: .milliseconds(50))
    }
    #expect(verified >= 300)
    #expect(buffer.update(time: 0.5, seconds: 300, native: 1, playing: true) == verified - 0.5)
    #expect(buffer.update(time: 1, seconds: 300, native: 2, playing: false) == 2)
    buffer.stop()
    await #expect(throws: URLError(.cancelled)) { try await buffer.fetch(0) }
    await client.close(session.session)
  }

  @Test @MainActor func playbackFeedbackRendersTimeAndLevelAtBothLimits() async throws {
    try await render(
      VStack {
        PlaybackIndicator(symbol: "backward.fill", text: "00:12 / 01:20")
        PlaybackIndicator(symbol: "speaker.slash.fill", text: "0%", progress: 0)
        PlaybackIndicator(symbol: "sun.max.fill", text: "100%", progress: 1)
      })
  }

  @Test func dragThresholdAndLimits() {
    var drag = PlaybackDrag()
    var volume = 0.5
    var dimming = 0.0
    func move(_ width: CGFloat, _ height: CGFloat, from start: CGFloat = 0) {
      drag.update(
        .init(
          translation: CGSize(width: width, height: height), startX: start,
          size: CGSize(width: 100, height: 100)), current: 30, duration: 240,
        volume: &volume, dimming: &dimming)
    }
    move(5, 5)
    #expect(drag.destination == nil && dimming == 0)
    move(50, 0)
    #expect(drag.destination == 120)
    move(-100, 0)
    #expect(drag.destination == 0)
    move(0, 80)
    #expect(dimming == 0)
    drag = PlaybackDrag()
    move(0, 100)
    #expect(dimming == 0.85)
    move(0, 25)
    #expect(dimming == 0.25)
    drag = PlaybackDrag()
    move(0, -90, from: 80)
    #expect(volume == 1)
    move(0, 90, from: 80)
    #expect(volume == 0)
  }

  @Test func verticalSwipesStayOnTheirStartingSideAndReturnToBaseline() {
    var drag = PlaybackDrag()
    var volume = 0.75
    var dimming = 0.5
    func swipe(_ width: CGFloat, _ height: CGFloat, from start: CGFloat) {
      drag.update(
        .init(
          translation: CGSize(width: width, height: height), startX: start,
          size: CGSize(width: 200, height: 100)),
        current: 30, duration: 240, volume: &volume, dimming: &dimming, maximumDimming: 1)
    }
    swipe(0, -25, from: 30)
    #expect(drag.adjustingBrightness == true && dimming == 0.25 && volume == 0.75)
    swipe(150, 80, from: 30)
    #expect(dimming == 1 && drag.destination == nil)
    swipe(0, 0, from: 30)
    #expect(dimming == 0.5)
    drag = PlaybackDrag()
    swipe(0, 25, from: 175)
    #expect(drag.adjustingBrightness == false && volume == 0.5 && dimming == 0.5)
    swipe(-160, -25, from: 175)
    #expect(volume == 1 && drag.destination == nil)
  }

  @Test @MainActor func playerScrubKeepsInitialPositionUntilMovementAndClearsPreview() async throws
  {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var info = SessionInfo()
    info.url = "/play/example/video"
    #expect(PlayerScrub.seconds(at: -1, width: 300, duration: 120) == 0)
    #expect(PlayerScrub.seconds(at: 75, width: 300, duration: 120) == 30)
    #expect(PlayerScrub.seconds(at: 310, width: 300, duration: 120) == 120)
    #expect(PlayerScrub.seconds(at: 75, width: 0, duration: 120) == 0)
    var scrub = PlayerScrub()
    #expect(scrub.position(current: 55) == 55)
    #expect(await scrub.previewURL(client: client, info: info) == nil)
    let start = scrub.edit(true, current: 55)
    #expect(start == nil && scrub.dragging)
    #expect(scrub.position(current: 56) == 55)
    scrub.move(to: 94.75)
    let repeated = scrub.edit(true, current: 57)
    #expect(repeated == nil && scrub.position(current: 58) == 94.75)
    let preview = await scrub.previewURL(client: client, info: info)
    #expect(preview?.path == "/play/example/94.jpg")
    scrub.preview = preview
    try await render(scrub.feedback)
    let destination = scrub.edit(false, current: 59)
    #expect(destination == 94.75 && !scrub.dragging && scrub.preview == nil)
  }

  @Test @MainActor func lockedControlsIgnoreSeekAndBoostAndRestoreVolume() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    var info = SessionInfo()
    info.duration = 80
    model.info = info
    model.paused = false
    model.speed = 1.25
    @Bindable var presentation = PlaybackVisibility()
    let visible = $presentation.visible
    func controls(_ locked: Bool) -> PlaybackGestures {
      PlaybackGestures(
        model: model, locked: locked, seconds: 15,
        volume: .constant(1), dimming: .constant(0),
        visible: visible, interaction: .constant(.distantPast))
    }
    controls(true).toggleVisibility()
    #expect(presentation.visible)
    controls(false).toggleVisibility()
    #expect(!presentation.visible)
    controls(true).doubleTap(at: 90, width: 100)
    await controls(true).updateHold(true)
    #expect(model.current == 0 && !model.temporary)
    controls(false).doubleTap(at: 90, width: 100)
    #expect(model.paused && model.current == 0)
    controls(false).doubleTap(at: 1, width: 100)
    #expect(!model.paused && model.current == 0)
    await controls(false).updateHold(true)
    #expect(model.temporary)
    try await render(
      PlayerScreen(client: client, clip: Clip(), episodes: [], mode: "auto", model: model).overlay)
    await controls(false).updateHold(false)
    #expect(!model.temporary && model.speed == 1.25)
    var volume = 0.35
    var previous = 1.0
    SessionControls.toggleMute(volume: &volume, previous: &previous)
    #expect(volume == 0 && previous == 0.35)
    SessionControls.toggleMute(volume: &volume, previous: &previous)
    #expect(volume == 0.35)
    model.info = nil
    model.close()
  }

  @Test @MainActor func unavailableDiscChangesPreserveTheSession() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    var info = SessionInfo()
    info.duration = 150
    info.discTitles = ["title-1", "title-2"]
    info.discAngles = 2
    info.discTitle = "title-1"
    info.sidecars = ["show.srt"]
    model.info = info
    model.subtitleDelay = 100
    model.current = 60
    model.switchAngle(3)
    model.switchTitle("missing")
    #expect(model.audioTask == nil)
    model.switchAngle(2)
    await model.audioTask?.value
    #expect(!model.trackError.isEmpty && model.discAngle == 0)
    model.switchTitle("title-2")
    await model.audioTask?.value
    #expect(model.info?.discTitle == "title-1" && model.current == 60)
    var clip = Clip()
    clip.playable = true
    clip.id = "first"
    clip.episode = "1"
    var next = clip
    next.episode = "2"
    next.id = "second"
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: [clip, next], mode: "auto", model: model)
    try await render(screen.rateChoices)
    model.info = nil
    model.close()
  }

  @Test @MainActor func offlineCaptionSelectionUsesLocalTextAndHandlesMissingBitmapPair()
    async throws
  {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let store = try DownloadStore(directory: directory)
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var clip = Clip()
    clip.id = "local"
    clip.path = "local.mp4"
    let copy = try store.entry(client.address, clip: clip)
    var info = SessionInfo()
    info.session = "local"
    info.duration = 60
    info.sidecars = ["local.srt", "local.idx"]
    copy.playback = try info.serializedData()
    copy.size = 3
    copy.received = 3
    try Data([1, 2, 3]).write(to: copy.file(in: directory))
    let text = Data("1\n00:00:01,000 --> 00:00:04,000\n本机字幕\n\n".utf8)
    try text.write(to: store.sidecar(copy, index: 0))
    try Data([1, 2, 3]).write(to: store.sidecar(copy, index: 1))
    let local = try #require(
      OfflinePlayback(store: store, client: client, clip: clip, native: false))
    let model = PlayerModel(client: client, downloads: store)
    model.offline = local
    model.info = local.session
    model.current = 2
    model.subtitle = "1"
    defer { model.close() }
    #expect(try local.subtitleWindow(0).text(at: 2) == "本机字幕")
    let screen = PlayerScreen(client: client, clip: clip, episodes: [], mode: "auto", model: model)
    try await render(screen.captions)

    model.subtitle = "2"
    try await render(screen.captions)
    #expect(throws: URLError.self) { try local.graphicFile(1, paired: true) }

  }

  @Observable private final class PlaybackVisibility {
    var visible = true
  }

  @Test @MainActor func unavailableServiceReportsFailureInBothModes() async {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    let clip = Clip()
    let preferences = TrackPreferences(clip, server: client.address)
    for mode in ["direct", "auto"] {
      do {
        _ = try await model.negotiate(clip, mode: mode, preferences: preferences)
        Issue.record("Unexpected session from unavailable service")
      } catch {
        #expect(model.engine == "apple")
      }
    }
  }
#endif

#if os(macOS)
  @Test @MainActor func mountedDragsPreviewBeforeReleaseAndRespectLock() async throws {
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

  @MainActor private func checkRail(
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
#endif
