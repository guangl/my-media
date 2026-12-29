#if os(macOS)
  import AVKit
  import MediaPlayerCore
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Test @MainActor func desktopEpisodeCardsReserveTwoLinesEvenForShortFirstEpisode() throws {
    for width: CGFloat in [140, 200] {
      let short = DesktopEpisodeCaption(title: "序章").frame(width: width)
      let long = DesktopEpisodeCaption(title: String(repeating: "风越过长满雏菊的山坡", count: 5))
        .frame(width: width)
      let first = try #require(ImageRenderer(content: short).nsImage)
      let next = try #require(ImageRenderer(content: long).nsImage)
      #expect(first.size.height >= 28)
      #expect(abs(first.size.height - next.size.height) <= 1)
    }
  }

  @Test func playbackMeasurementsOnlyAccompanyTheirOwnCheckpoint() {
    var request = WatchRequest()
    request.session = "current"
    request.sequence = 2
    let sample = PlaybackSample(
      session: "current", sequence: 2, buffer: 8.6, bitrate: 4_123_456, drops: 3, prefetched: 1024,
      state: "waiting")
    #expect(sample.headers(for: request)["x-mymedia-playback-state"] == ["waiting"])
    #expect(sample.headers(for: request)["x-mymedia-dropped-frames"] == ["3"])
    #expect(sample.headers(for: request)["x-mymedia-prefetched-bytes"] == ["1024"])
    #expect(sample.headers(for: request)["x-mymedia-buffer-seconds"] == ["8"])
    #expect(sample.headers(for: request)["x-mymedia-media-bps"] == ["4123456"])
    let invalid = PlaybackSample(session: "current", sequence: 2, buffer: .nan, bitrate: .infinity)
    #expect(invalid.headers(for: request).isEmpty)
    request.sequence = 3
    #expect(sample.headers(for: request).isEmpty)
    request.sequence = 2
    request.session = "other"
    #expect(sample.headers(for: request).isEmpty)
  }

  @Test @MainActor func playerRequiresVideoBeforeReportingMediaRate() {
    #expect(PlayerModel.mediaRate(video: 0, audio: 128_000) == 0)
    #expect(PlayerModel.mediaRate(video: 4_000_000, audio: .nan) == 4_000_000)
    #expect(PlayerModel.mediaRate(video: 4_000_000, audio: 128_000) == 4_128_000)
  }

  private func preferences() throws -> (String, UserDefaults) {
    let name = UUID().uuidString
    return (name, try #require(UserDefaults(suiteName: name)))
  }

  @Test @MainActor func outputControlsUseNativeVolumeSpeedAndSubtitleClock() {
    let model = PlayerModel(client: PlaybackClient(address: "file:///test"), downloads: nil)
    model.setVolume(0.32)
    #expect(abs(model.native.volume - 0.32) < 0.001)
    model.current = 2
    model.captionRate = 1.25
    model.subtitleDelay = -250
    #expect(model.subtitleTime == 2.8125)
    model.setRate(1.25)
    model.setRate(2, boost: true)
    #expect(model.actualSpeed == 2 && model.speed == 1.25)
    model.close()
  }
  @Test @MainActor func outputControlsRenderExpandedSettingsAndBilingualCaption() async throws {
    let (name, defaults) = try preferences()
    defer { defaults.removePersistentDomain(forName: name) }
    defaults.set(true, forKey: "captionExpanded")
    defaults.set(true, forKey: "pictureExpanded")
    defaults.set("黄色", forKey: "captionColor")
    defaults.set("圆体", forKey: "captionFont")
    defaults.set("繁体", forKey: "captionScript")
    defaults.set(32.0, forKey: "captionSize")
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    var clip = Clip()
    clip.series = "双语"
    model.trackPreferences = TrackPreferences(clip, server: client.address, defaults: defaults)
    let text = "简体字幕\nEnglish"
    model.importedCaptions = SubtitleWindow(
      start: 0, cues: [.init(range: 0..<2, text: text)], frames: [])
    model.captionRate = 1.25
    model.subtitleDelay = -100
    try await render(Form { CaptionControls(model: model) }.defaultAppStorage(defaults))
    try await render(
      Form {
        CurrentOutput(player: model)

      }.defaultAppStorage(defaults))
    try await render(
      Form { LanguageOptions() }.defaultAppStorage(defaults))
    let screen = PlayerScreen(client: client, clip: clip, episodes: [], mode: "auto", model: model)
    let visible = try captionBitmap(screen.captions, defaults: defaults)
    model.current = 3
    let expired = try captionBitmap(screen.captions, defaults: defaults)
    #expect(visible != expired)
    #expect(model.importedCaptions?.text(at: model.subtitleTime) == "")
  }

  @MainActor private func captionBitmap(_ view: some View, defaults: UserDefaults) throws -> Data {
    let renderer = ImageRenderer(
      content: view.frame(width: 520, height: 200).background(.black)
        .defaultAppStorage(defaults))
    let image = try #require(renderer.cgImage)
    let bitmap = NSBitmapImageRep(cgImage: image)
    return try #require(bitmap.representation(using: .png, properties: [:]))
  }
#endif

#if os(macOS)
  @Test @MainActor func outputControlsRestoreMarksJumpAndReset() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    #expect(!model.jump(to: "12"))
    var info = SessionInfo()
    info.duration = 4500
    info.sidecars = ["sample.chs.srt"]
    info.url = "/play/unavailable/original"
    model.info = info
    #expect(model.jump(to: " 1:01:02.5 ") && model.current == 3662.5)
    #expect(model.jump(to: "1:05") && model.current == 65)
    #expect(model.jump(to: "3.2") && model.current == 3.2)
    for value in ["1::2", "60:61", "-1", "1:2:3:4", "nan", "inf", "1.5:30", ""] {
      #expect(!model.jump(to: value) && model.current == 3.2)
    }
    var mark = PlaybackPoint()
    mark.start = 30
    mark.end = 55
    model.seekToPoint(mark)
    #expect(model.current == 30)
    mark.end = 0
    model.seekToPoint(mark)
    #expect(model.current == 30)
    model.nextID = "stale"
    model.info = nil
    model.resetBuffer(limit: 320, cache: "hybrid")
    #expect(model.limit == 320 && model.cache == "hybrid" && model.nextID.isEmpty)
    model.info = info
    model.track("sid", value: info.sidecarKey(0))
    let screen = PlayerScreen(
      client: client, clip: Clip(), episodes: [], mode: "auto", model: model)
    try await render(screen.captions)
    #expect(model.error.isEmpty && model.paused)
    model.track("sid", value: "1")
    try await render(screen.captions)
    #expect(model.error.isEmpty && model.current == 30)
  }

  @Test(ExclusiveAppKitInput(), arguments: ["one", "shuffle", "loop", "next", "replayDuringWait"])
  @MainActor func outputControlsPreloadAndPlaybackModeTransitions(mode: String) async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var info = SessionInfo()
    info.duration = 200
    var clip = Clip()
    clip.playable = true
    clip.id = "first"
    clip.episode = "1"
    var next = clip
    next.id = "second"
    next.episode = "2"
    clip.progress.watched = true
    next.progress.watched = true
    info.completionMode = mode == "replayDuringWait" ? "next" : mode
    let current = PlayerModel(client: client, downloads: nil)
    current.info = info
    let warm = PlayerModel(client: client, downloads: nil)
    warm.info = info
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: [clip, next], mode: "auto",
      model: current)
    try await checkHandoff(screen, current, warm, mode, next.id)
  }

  @MainActor private func checkHandoff(
    _ screen: PlayerScreen, _ current: PlayerModel,
    _ warm: PlayerModel, _ mode: String, _ nextID: String
  ) async throws {
    let host = NSHostingView(rootView: screen)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 960, height: 540), styleMask: .borderless,
      backing: .buffered, defer: false)
    window.contentView = host
    defer {
      window.contentView = nil
      current.close()
      warm.close()
    }
    host.layoutSubtreeIfNeeded()
    // Let the player mount before delivering the end event. Parallel window setup can
    // occupy the main actor for longer than the entire countdown.
    try await Task.sleep(for: .milliseconds(250))
    current.warm = warm
    current.nextID = nextID
    current.current = 200
    let start = ContinuousClock.now
    current.finishPlayback()
    try await Task.sleep(for: .milliseconds(250))
    if mode == "one" {
      #expect(!current.ended && current.current == 0)
      return
    }
    #expect(current.ended && current.paused)
    #expect(current.warm === warm)
    #expect(warm.paused)
    if mode == "replayDuringWait" {
      current.pause(false)
      try await Task.sleep(for: .milliseconds(5500))
      #expect(!current.finished && !current.ended && !current.paused)
    } else {
      while !current.finished && start.duration(to: .now) < .seconds(15) {
        try await Task.sleep(for: .milliseconds(30))
      }
      #expect(start.duration(to: .now) >= .seconds(5))
      #expect(current.finished && current.warm == nil)
      #expect(!warm.paused)
    }
  }
#endif

#if os(macOS)
  @Test @MainActor func outputControlsShowManualSkipWithoutChangingPositionAndRestoreMark()
    async throws
  {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var clip = Clip()
    clip.id = UUID().uuidString
    clip.title = "测试"
    var info = SessionInfo()
    info.duration = 120
    info.mode = "direct"
    info.reason = "原始文件"
    info.chapters = [
      .with {
        $0.seconds = 30
        $0.title = "正片"
      }
    ]
    info.sidecars = ["字幕.srt"]
    let model = PlayerModel(client: client, downloads: nil)
    model.info = info
    model.skips.plan = EpisodeSkips(
      revision: 1, duration: 120,
      segments: [.init(kind: "recap", start: 0, end: 12, action: "manual")])
    model.subtitleDelay = 500
    let point = PlaybackPoint(itemID: clip.id, start: 4)
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: [clip], mode: "auto", model: model,
      initialMark: point)
    try await render(screen.rateChoices)
    try await render(screen)
    #expect(model.current == 4 && model.paused)
    #expect(model.skipMarker?.title == "跳过前情回顾")
    model.close()
  }

#endif

#if os(macOS)
  @Test func outputControlsReadSystemAudioRoute() {
    if let route = AudioRoute.current() {
      #expect(!route.name.isEmpty && route.channels > 0)
    }
  }
#endif

#if os(macOS)

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func playbackServiceProbeMeasuresBytesAndRoundTrip() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let info = try await client.start(try #require(env["MYMEDIA_ITEM"]), engine: "apple")
    let sample = try await client.probe(info, head: true)
    #expect(sample.bytes == 0 && sample.seconds > 0)
    #expect(await client.measureNetwork(info).contains("Mbps"))
    await client.close(info.session)
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_HANDOFF_VIDEO"] != nil))
  @MainActor func nativeEndWaitsFiveSecondsThenPlaysWatchedEpisode() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_HANDOFF_VIDEO"])
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var first = Clip()
    first.id = "1"
    first.episode = "1"
    first.playable = true
    first.progress.watched = true
    var next = first
    next.id = "2"
    next.episode = "2"
    let current = PlayerModel(client: client, downloads: nil)
    let warm = PlayerModel(client: client, downloads: nil)
    for model in [current, warm] {
      model.reviewAt = 0
      model.info = .with {
        $0.duration = 2
        $0.completionMode = "next"
      }
      let item = AVPlayerItem(url: URL(fileURLWithPath: path))
      model.native.replaceCurrentItem(with: item)
      model.watchEnd(of: item)
    }
    let screen = PlayerScreen(
      client: client, clip: first, episodes: [first, next], mode: "auto", model: current)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 960, height: 540),
      styleMask: .borderless, backing: .buffered, defer: false)
    defer {
      window.contentView = nil
      current.close()
      warm.close()
    }
    window.contentView = NSHostingView(rootView: screen)
    window.contentView?.layoutSubtreeIfNeeded()
    current.pause(false)
    let limit = ContinuousClock.now + .seconds(15)
    while !current.ended && .now < limit { try await Task.sleep(for: .milliseconds(10)) }
    try #require(current.ended && current.paused && current.current > 1)
    let start = ContinuousClock.now
    current.endPreload()
    current.warm = warm
    current.nextID = next.id
    while !current.finished && .now < limit { try await Task.sleep(for: .milliseconds(10)) }
    let delay = start.duration(to: .now)
    try #require(current.finished && delay >= .milliseconds(4980) && delay < .seconds(6))
    try await Task.sleep(for: .milliseconds(500))
    #expect(!warm.paused && warm.native.currentTime().seconds > 0)
    print("AVPlayer handoff", delay, "second item", warm.native.currentTime().seconds)
  }
#endif
