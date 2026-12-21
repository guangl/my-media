#if os(macOS)
  import AVKit
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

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
    model.audioDelay = 50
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
    model.audioDelay = 500
    model.subtitleDelay = -500
    model.resetTiming()
    #expect(model.audioDelay == 0 && model.subtitleDelay == 0)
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

  @Test @MainActor func outputControlsPreloadAndPlaybackModeTransitions() async throws {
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
    for mode in ["one", "shuffle", "loop"] {
      info.completionMode = mode
      let current = PlayerModel(client: client, downloads: nil)
      current.info = info
      current.ended = true
      let warm = PlayerModel(client: client, downloads: nil)
      warm.info = info
      current.warm = warm
      current.nextID = next.id
      let screen = PlayerScreen(
        client: client, clip: clip, episodes: [clip, next], mode: "auto",
        model: current)
      try await render(screen)
      if mode == "one" {
        #expect(!current.ended && current.current == 0)
      } else {
        #expect(current.warm == nil && current.nextID.isEmpty)
      }
      current.close()
      warm.close()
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
    try await render(screen.options)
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
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_SYNC_MP4"] != nil))
  @MainActor func nativeTimingKeepsVideoAndOffsetsOnlyAudio() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_SYNC_MP4"])
    let expected = try await AVURLAsset(url: URL(fileURLWithPath: path)).load(.duration)
    for delay in [-250, 250] {
      let asset = try await PlayerModel.alignedAsset(
        AVURLAsset(url: URL(fileURLWithPath: path)), milliseconds: delay)
      let item = AVPlayerItem(asset: asset)
      let audio = try await item.asset.loadTracks(withMediaType: .audio)
      let first = try #require(audio.first)
      let segments = try await first.load(.segments)
      let start = try #require(segments.first(where: { !$0.isEmpty })?.timeMapping)
      #expect(abs(start.target.start.seconds - Double(max(0, delay)) / 1000) < 0.03)
      let duration = try await item.asset.load(.duration)
      #expect(abs(duration.seconds - expected.seconds) < 0.04)
    }
  }
#endif
