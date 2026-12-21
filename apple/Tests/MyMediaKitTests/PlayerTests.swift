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

  @Test func verticalSwipesStayOnTheirStartingSideAndReturnToBaseline() {
    var drag = PlaybackDrag()
    var volume = 0.75
    var dimming = 0.5
    func swipe(_ x: CGFloat, _ y: CGFloat, from start: CGFloat) {
      drag.update(
        .init(
          translation: CGSize(width: x, height: y), startX: start,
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

  @Test @MainActor func playbackIndicatorsRenderAtCompactSize() async throws {
    try await render(
      VStack(spacing: 16) {
        PlaybackIndicator(symbol: "forward.fill", text: "06:04 / 23:40")
        PlaybackSpeedIndicator()
        PlaybackIndicator(symbol: "sun.max.fill", text: "65%", progress: 0.65)
        PlaybackIndicator(symbol: "speaker.wave.2.fill", text: "30%", progress: 0.3)
      }.padding(32).background(Color.gray),
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_INDICATOR_SNAPSHOT"])
  }

  @Test @MainActor func speedIndicatorMatchesCompactReference() throws {
    let renderer = ImageRenderer(
      content: PlaybackSpeedIndicator(animated: false)
        .frame(width: 156, height: 63).background(Color(white: 0.55)))
    renderer.scale = 2
    let bitmap = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
    #expect(try #require(bitmap.colorAt(x: 30, y: 32)).brightnessComponent < 0.3)
    #expect(try #require(bitmap.colorAt(x: 30, y: 24)).brightnessComponent > 0.5)
    if let path = ProcessInfo.processInfo.environment["MYMEDIA_SPEED_SNAPSHOT"] {
      let data = try #require(bitmap.representation(using: .png, properties: [:]))
      try data.write(to: URL(fileURLWithPath: path))
    }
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
    try await waitForSwitch(model)
    #expect(model.subtitle == "1" && model.audio == "1")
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
    // Allow snapshots to settle and playlist queries to pass their 250 ms debounce.
    let wait = snapshot != nil || view is PlaylistSearch ? 850 : 200
    try await Task.sleep(for: .milliseconds(wait))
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
    let catalog = try await StatusClient.client(address).catalog(request: query)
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
      .libraries
    let source = try #require(libraries.first { $0.id == query.libraryID })
    let search = CatalogQuery(library: source.id, search: "Orbit", filter: "", allLibraries: true)
    let found = try await StatusClient.client(address).catalog(request: search.request(after: ""))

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

    #expect(missingRating.items.isEmpty)
    try await render(Thumbnail(client: client, clip: clip))
    try await verifyDetails(client, clip, query.libraryID)
    let earlier = DateInterval(start: Date(timeIntervalSince1970: 1), duration: 86400)
    let past = try await client.records("history", interval: earlier)
    #expect(past.records.isEmpty && past.count == 0 && past.elapsed == 0)
    try await render(RejectedProgress(client: client))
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
    )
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
