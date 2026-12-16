#if os(macOS)
  import AVKit
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Test @MainActor func arrowTapAndHold() async throws {
    let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
    model.info = SessionInfo.with { $0.duration = 90 }
    model.current = 30
    model.setRate(1.5)
    model.pause(false)
    let scan = PlaybackScan(model)
    scan.press(-1, at: 10)
    scan.release(-1, seconds: 10, at: 10.1)
    #expect(model.current == 20)
    scan.press(1, at: 11)
    scan.release(1, seconds: 10, at: 11.15)
    #expect(model.current == 30)
    scan.press(1, at: 12)
    scan.begin()
    #expect(model.actualSpeed == 2 && !model.paused)
    scan.release(1, seconds: 10, at: 13)
    #expect(model.actualSpeed == 1.5 && model.current == 30)
    scan.press(-1, at: 14)
    scan.release(-1, seconds: 10, at: 15.32)
    #expect(model.current == 28 && !model.paused)
    scan.press(-1, at: 16)
    scan.begin()
    #expect(model.paused && model.scanDirection == -1)
    scan.cancel()
    #expect(!model.paused && model.scanDirection == 0)
    model.pause(true)
    scan.press(1, at: 18)
    scan.begin()
    scan.cancel()
    #expect(model.paused && model.actualSpeed == 1.5)
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_FIXTURE"] != nil))
  @MainActor func nativePlayerWindowControls() async throws {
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
      styleMask: [.borderless, .resizable], backing: .buffered,
      defer: false)
    window.isReleasedWhenClosed = false
    window.title = "MyMedia Player Fixture"
    @MainActor final class Visibility { var hidden = false }
    let visibility = Visibility()
    struct Fixture: View {
      let visibility: Visibility
      let screen: PlayerScreen
      @State private var columns: NavigationSplitViewVisibility = .all
      @State private var play = false
      var body: some View {
        NavigationSplitView(columnVisibility: $columns) {
          Text("资料库")
        } detail: {
          NavigationStack {
            Text("详情").navigationDestination(isPresented: $play) { screen }
          }
        }.navigationSplitViewStyle(.balanced).environment(\.playerColumns, $columns).task {
          play = true
        }
        .onChange(of: columns) { _, value in visibility.hidden = value == .detailOnly }
      }
    }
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
    window.toolbar?.isVisible = false
    if ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_DRAG"] != nil {
      let key = "playerBar.vertical"
      func mouse(_ type: NSEvent.EventType, y: CGFloat) {
        let event = NSEvent.mouseEvent(
          with: type, location: CGPoint(x: 480, y: y), modifierFlags: [],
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

  @Test @MainActor func navigationDefersPlayerCreationUntilSessionIsUsed() {
    let client = PlaybackClient(address: "file:///invalid")
    let session = PlaybackSession(client: client)
    #expect(session.model == nil)
    let first = session.resolve()
    #expect(session.resolve() === first)
    let injected = PlaybackSession(client: client, model: first)
    #expect(injected.resolve() === first)
    let next = PlaybackSession(client: client)
    #expect(next.resolve() !== first)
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

  @Test func displayAndTime() {
    #expect(clockText(.infinity) == "0:00:00")
    #expect(clockText(-2) == "0:00:00")
    #expect(clockText(3661.9) == "1:01:01")
    var clip = Clip()
    clip.title = "Orbit"
    #expect(clip.display == "Orbit")
    clip.season = "1"
    clip.episode = "2"
    #expect(clip.display == "Orbit · S1 E2")
    #expect(clip.summary.isEmpty)
    clip.fields = [
      .with {
        $0.key = "summary"
        $0.value = "Series"
      },
      .with {
        $0.key = "episodeSummary"
        $0.value = "Episode"
      },
    ]
    #expect(clip.summary == "Episode")
  }

  @Test @MainActor func seekAndRate() async throws {
    let client = PlaybackClient(address: "file:///invalid")
    let model = PlayerModel(client: client)
    await model.open(Clip())
    #expect(!model.error.isEmpty)
    model.mpv = nil
    var info = SessionInfo()
    info.duration = 20
    info.fps = 25
    info.url = "/play/../config"
    #expect(throws: URLError.self) { try client.mediaURL(info) }
    #expect(await client.measure(info) == "无法完成测速")
    model.info = info
    model.setRate(0)
    #expect(model.speed == 0.5)
    model.setRate(1, boost: true)
    #expect(model.actualSpeed == 2)
    model.seek(100)
    #expect(model.current == 20)
    model.pause(true)
    #expect(model.paused && model.actualSpeed == 0.5)
    model.ended = true
    model.pause(false)
    #expect(model.current == 0 && !model.ended)
    model.setVolume(0.25)
    #expect(model.native.volume == 0.25)
    model.track("aid", value: "2")
    model.track("sid", value: "no")
    #expect(model.audio == "2" && model.subtitle == "no")
    model.close()
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_ALT"] != nil))
  @MainActor func switchAudioAndLoadNativeSubtitles() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let model = PlayerModel(client: client)
    defer { model.close() }
    var clip = Clip()
    clip.id = try #require(env["MYMEDIA_ALT"])
    await model.open(clip, preload: true)
    let original = try #require(model.info)
    model.track("sid", value: "1")
    model.track("aid", value: "1")
    #expect(model.subtitle == "1" && model.audio == "1")
    model.mpv = nil
    model.engine = "apple"
    model.native.volume = 0
    model.track("aid", value: "no")
    #expect(model.native.isMuted)
    model.track("aid", value: "2")
    #expect(model.switchingAudio)
    model.track("aid", value: "1")
    try await waitForSwitch(model)
    let session = try #require(model.info)
    #expect(session.session != original.session)
    #expect(model.audio == "2" && !model.native.isMuted && model.trackError.isEmpty)
    let url = try client.mediaURL(session)
    let window = try await SubtitleWindow.load(url: url, track: 0, start: 0)
    #expect(window.text(at: 2) == "字幕测试")
    #expect(window.text(at: 7).isEmpty)
    await #expect(throws: URLError.self) {
      try await SubtitleWindow.load(url: url, track: 99, start: 0)
    }
    model.current = 2
    let screen = PlayerScreen(client: client, clip: clip, episodes: [], mode: "auto", model: model)
    try await render(screen.screen)
    model.track("aid", value: "99")
    try await waitForSwitch(model)
    #expect(!model.trackError.isEmpty)
    #expect(model.info?.session == session.session && model.audio == "2")
    model.track("aid", value: "1")
    try await waitForSwitch(model)
    #expect(model.audio == "1" && model.trackError.isEmpty)
    model.track("sid", value: "no")
    #expect(model.subtitle == "no")
  }

  @MainActor private func waitForSwitch(_ model: PlayerModel) async throws {
    for _ in 0..<200 where model.switchingAudio {
      try await Task.sleep(for: .milliseconds(25))
    }
    try #require(!model.switchingAudio)
  }

  @MainActor func render(_ view: some View, snapshot: String? = nil) async throws {
    let host = NSHostingView(rootView: view.frame(width: 960, height: 800))
    host.frame = NSRect(x: 0, y: 0, width: 960, height: 800)
    let window = NSWindow(
      contentRect: host.frame, styleMask: .borderless,
      backing: .buffered, defer: false)
    window.contentView = host
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(850))
    host.layoutSubtreeIfNeeded()
    let image = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: image)
    #expect(image.pixelsWide >= 960 && image.pixelsHigh >= 800)
    if let snapshot {
      let bytes = try #require(image.representation(using: .png, properties: [:]))
      try bytes.write(to: URL(fileURLWithPath: snapshot))
    }
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_LIBRARY"] != nil))
  @MainActor func libraryAndPlayer() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let client = PlaybackClient(address: address)
    var query = Mymedia_V1_CatalogRequest()
    query.libraryID = try #require(env["MYMEDIA_LIBRARY"])
    let catalog = try await StatusClient.client(address).catalog(request: query).result.get()
    let clip = try #require(catalog.items.first { $0.season == "2" })
    let name = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: name))
    defer { defaults.removePersistentDomain(forName: name) }
    for endpoint in ["file:///offline", address] {
      defaults.set(endpoint, forKey: "server")
      try await render(ConnectionView().defaultAppStorage(defaults))
    }
    try await render(MediaHome(address: "file:///offline"))
    try await render(MediaHome(address: address))
    let libraries = try await StatusClient.client(address).listLibraries(request: .init())
      .result.get().libraries
    let source = try #require(libraries.first { $0.id == query.libraryID })
    let search = CatalogQuery(library: source.id, search: "Orbit", filter: "", allLibraries: true)
    let found = try await StatusClient.client(address).catalog(request: search.request(after: ""))
      .result.get()
    #expect(found.items.contains { $0.libraryID == source.id && $0.libraryName == source.name })
    try await render(
      CatalogSearch(
        client: client, selected: source, libraries: libraries,
        library: .constant(source.id), search: search.search))
    let rules = CatalogRules(values: ["watch": "new", "minRating": "8"])
    let saved = LibraryLists(current: rules, saved: ["高分未看": rules])
    try await render(CatalogFilters(lists: .constant(saved)))
    let filtered = CatalogQuery(library: source.id, search: "Orbit", filter: "", rules: rules)
    let missingRating = try await StatusClient.client(address).catalog(
      request: filtered.request(after: "")
    )
    .result.get()
    #expect(missingRating.items.isEmpty)
    try await render(Thumbnail(client: client, clip: clip))
    try await verifyDetails(client, clip, query.libraryID)
    let earlier = DateInterval(start: Date(timeIntervalSince1970: 1), duration: 86400)
    let past = try await client.records("history", interval: earlier)
    #expect(past.records.isEmpty && past.count == 0 && past.elapsed == 0)
    try await render(HistoryView(client: client))
    try await verifyPlayer(client, clip, catalog.items)
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_LIBRARY"] != nil))
  @MainActor func matchVersionByTracks() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let library = try #require(env["MYMEDIA_LIBRARY"])
    let tracks = CatalogRules(
      values: ["chinese": "yes", "mandarin": "yes", "versions": "yes"], order: "duration_desc")
    let versions = CatalogQuery(library: library, search: "", filter: "", rules: tracks)
    let response = try await StatusClient.client(address).catalog(
      request: versions.request(after: "")
    ).result.get()
    let alternate = try #require(env["MYMEDIA_ALT"])
    #expect(response.items.map(\.id) == [alternate])
    try await render(CatalogSelection(rules: .constant(tracks), sortedByGroup: false) {})
    try await render(CatalogFilters(lists: .constant(LibraryLists(current: tracks))))
  }

  @MainActor private func verifyDetails(_ client: PlaybackClient, _ clip: Clip, _ library: String)
    async throws
  {
    var detailed = clip
    for (key, value) in [
      ("rating", "8.5"), ("original", "Orbit"), ("actors", "Alex"),
      ("episodeTitle", "返航"), ("summary", "作品简介"), ("episodeSummary", "分集简介"),
    ] {
      detailed.fields.append(
        .with {
          $0.key = key
          $0.value = value
        })
    }
    try await render(ClipDetail(client: client, library: library, clip: detailed))
    try await render(LocalIndex(client: client, library: library, item: detailed, kind: "music"))
  }

  @MainActor private func verifyPlayer(_ client: PlaybackClient, _ clip: Clip, _ episodes: [Clip])
    async throws
  {
    let model = PlayerModel(client: client)
    defer { model.close() }
    await model.open(clip, preload: true)
    let info = try #require(model.info)
    #expect(model.paused && info.duration > 0)
    #expect(await client.measure(info).contains("Mbps"))
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: episodes, mode: "auto", model: model)
    #expect(screen.queue.count == 3)
    #expect(screen.transportLabel(info).contains("原画直放"))
    model.waiting = true
    model.paused = false
    try await render(screen.options)
    model.waiting = false
    model.setRate(1.5)
    model.pause(true)
    model.seek(4)
    model.draw()
    model.tick()
    model.reload()
    try await verifyNative(model, clip, info)
    try await render(screen)
    model.waiting = true
    try await render(screen.screen)
    model.error = "离线"
    try await render(screen.screen)
  }

  @MainActor private func verifyNative(_ model: PlayerModel, _ clip: Clip, _ info: SessionInfo)
    async throws
  {
    model.mpv = nil
    model.native.isMuted = true
    model.reload()
    model.pause(false)
    for _ in 0..<100 {
      if model.native.currentItem?.status == .readyToPlay { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    try await Task.sleep(for: .milliseconds(250))
    model.tick()
    #expect(model.native.currentItem?.status == .readyToPlay)
    model.current = info.duration - 4
    model.buffer = 6
    model.prefetch(clip)
    #expect(model.take("wrong") == nil)
    model.endPreload()
    model.waiting = true
    model.prefetch(clip)
    #expect(model.take(clip.id) == nil)
    model.waiting = false
    model.pause(true)
    let surface = PlaybackSurface(player: model.native, standardRange: true)
    #expect(surface.layer === surface.video && surface.video.player === model.native)
    #expect(surface.video.videoGravity == .resizeAspect)
    InlinePlayer.dismantleNSView(surface, coordinator: ())
    #expect(surface.video.player == nil)
    model.toggleWindow()
    #expect(model.floating == nil)
  }

  @Test func seekSurvivesReloadAndReleasesTargetAfterRecovery() {
    var seek = PendingSeek()
    func accepts(_ time: Double) -> Bool { seek.accept(time) }
    let first = seek.begin(131)
    seek.complete(first, succeeded: false)
    #expect(!accepts(61))
    #expect(seek.destination == 131)
    let retry = seek.begin(131)
    seek.complete(first, succeeded: true)
    #expect(!accepts(131))
    seek.complete(retry, succeeded: true)
    #expect(!accepts(61))
    #expect(accepts(131.25))
    #expect(seek.destination == nil)
    let old = seek.begin(70)
    let latest = seek.begin(0)
    seek.complete(old, succeeded: true)
    #expect(!accepts(70))
    seek.complete(latest, succeeded: true)
    #expect(accepts(0))
  }
#endif

#if os(macOS)
  @Test func diagnosisUsesLiveDeliveryAndLocalSignals() {
    var policy = BufferPolicy(limitMiB: 128, speed: 2, bitrate: 10e6, throughput: 15e6)
    func issue(buffer: Double = 0, offline: Bool = false, reachable: Bool? = nil) -> String {
      policy.diagnosis(waiting: true, offline: offline, buffer: buffer, reachable: reachable) ?? ""
    }
    #expect(issue().contains("传输速度"))
    #expect(issue(buffer: 5).contains("解码"))
    #expect(issue(reachable: false).contains("未响应"))
    #expect(issue(offline: true, reachable: false).contains("本机"))
    policy.throughput = 0
    #expect(issue().contains("尚未收到"))
    policy.throughput = 30e6
    #expect(issue().contains("补充"))
    #expect(policy.diagnosis(waiting: false, offline: false, buffer: 0, reachable: false) == nil)
  }
#endif
