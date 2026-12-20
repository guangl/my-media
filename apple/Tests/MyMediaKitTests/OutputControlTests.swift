#if os(macOS)
  import AVKit
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Test @MainActor func outputRespectsBackingPixelsAndSourceAspect() {
    let uhd = CGSize(width: 3840, height: 2160)
    let large = CGSize(width: 7680, height: 4320)
    let (width, height) = MPV.raster(view: uhd, video: large)
    #expect(width == 3840 && height == 2160)
    #expect(MPV.raster(view: large, video: large).0 == 7680)
    #expect(MPV.raster(view: large, video: uhd).0 == 3840)
    #expect(MPV.raster(view: uhd, video: CGSize(width: 1080, height: 1920)).1 == 1920)
    let capped = MPV.raster(
      view: CGSize(width: 16384, height: 16384), video: CGSize(width: 16384, height: 16384))
    #expect(capped.0 * capped.1 <= 33_177_600)
  }

  @Test @MainActor func softwareDecodeReportsMissingInputOnce() async throws {
    let player = try #require(MPV(muted: true))
    let missing = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try player.load(missing, start: 0)
    for _ in 0..<100 {
      _ = player.frame()
      if player.takeFailure() < 0 {
        #expect(player.takeFailure() == 0)
        return
      }
      try await Task.sleep(for: .milliseconds(20))
    }
    Issue.record("Missing playback failure")
  }

  private func preferences() throws -> (String, UserDefaults) {
    let name = UUID().uuidString
    return (name, try #require(UserDefaults(suiteName: name)))
  }

  @Test func outputControlsKeepPassthroughExplicitAndLocal() throws {
    let (name, defaults) = try preferences()
    defer { defaults.removePersistentDomain(forName: name) }
    let baseline = OutputPreferences(defaults: defaults)
    #expect(baseline.channels.setting == "auto-safe")
    #expect(baseline.bitstream.isEmpty)
    defaults.set("保留多声道", forKey: "localChannels")
    defaults.set(true, forKey: "localPassthrough")
    let surround = OutputPreferences(defaults: defaults)
    #expect(surround.channels.setting == "auto")
    #expect(surround.bitstream.contains("truehd"))
    defaults.set("立体声", forKey: "localChannels")
    let stereo = OutputPreferences(defaults: defaults)
    #expect(stereo.channels.setting == "stereo" && stereo.bitstream.isEmpty)
    let (other, separate) = try preferences()
    defer { separate.removePersistentDomain(forName: other) }
    #expect(OutputPreferences(defaults: separate) == baseline)
  }

  @Test @MainActor func outputControlsApplyMPVTimingAndKeepExternalTrackExclusive() async throws {
    guard let mpv = MPV(muted: true) else { return }
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    model.engine = "mpv"
    model.mpv = mpv
    model.cache = "disk"
    model.configureMPV(mpv)
    model.audioDelay = 350
    model.subtitleDelay = -250
    model.captionRate = 1.25
    model.setVolume(0.32)
    #expect(abs(mpv.number("volume") - 32) < 0.01)
    #expect(abs(mpv.number("audio-delay") - 0.35) < 0.001)
    #expect(abs(mpv.number("sub-delay") + 0.25) < 0.001)
    #expect(abs(mpv.number("sub-speed") - 0.8) < 0.001)
    #expect(mpv.text("audio-pitch-correction") == "yes")
    model.setRate(1.25)
    model.setRate(2, boost: true)
    #expect(mpv.number("speed") == 2 && model.speed == 1.25)
    model.pause(true)
    #expect(mpv.number("speed") == 1.25)
    var info = SessionInfo()
    info.tracks = ["audio · aac eng", "subtitle · srt eng"]
    info.sidecars = ["Movie.chs.srt"]
    model.info = info
    model.nextID = "warm"
    model.selectTrack("sid", value: info.sidecarKey(0))
    #expect(model.nextID.isEmpty && model.externalSubtitle(model.subtitle))
    #expect(mpv.text("sid") == "no")
    model.track("aid", value: "no")
    #expect(model.audio == "no")
    model.track("sid", value: "auto")
    #expect(!model.externalSubtitle(model.subtitle))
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
    model.engine = "mpv"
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
        LocalOutputControls()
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
  @Test @MainActor func outputControlsDecodePaddedPictureAndReportAudioFormat() async throws {
    guard let mpv = MPV(muted: true) else { return }
    let file = URL.temporaryDirectory.appending(path: UUID().uuidString + ".mkv")
    defer { try? FileManager.default.removeItem(at: file) }
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/bin/env")
    command.arguments = [
      "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=white:s=320x120:r=24:d=8",
      "-f", "lavfi", "-i", "sine=sample_rate=48000:duration=8", "-vf", "pad=320:180:0:30:black",
      "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", "-ac", "2", file.path,
    ]
    try command.run()
    command.waitUntilExit()
    if command.terminationStatus == 127 { return }
    try #require(command.terminationStatus == 0)
    let (name, defaults) = try preferences()
    defer { defaults.removePersistentDomain(forName: name) }
    defaults.set(true, forKey: "localSharpen")
    defaults.set(true, forKey: "localDenoise")
    defaults.set(true, forKey: "localDeinterlace")
    defaults.set("立体声", forKey: "localChannels")
    OutputPreferences(defaults: defaults).apply(to: mpv)
    mpv.automaticCrop = true
    let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
    model.engine = "mpv"
    model.mpv = mpv
    try mpv.load(file, start: 0)
    for _ in 0..<250 {
      model.draw()
      if let image = model.image, image.height < 720 { break }
      try await Task.sleep(for: .milliseconds(16))
    }
    let frame = try #require(model.image)
    #expect(frame.width == 1280 && (470...500).contains(frame.height))
    let filters = mpv.text("vf") ?? ""
    #expect(!filters.contains("unsharp") && !filters.contains("hqdn3d"))
    #expect(mpv.text("audio-out-params/samplerate") == "48000")
    #expect(mpv.text("audio-out-params/hr-channels") != nil)
    #expect(mpv.number("frame-drop-count") >= 0)
    try await render(CurrentOutput(player: model))
    let pip = try #require(await PipRenderer().render(frame, caption: "字幕 01"))
    #expect(pip.presentationTimeStamp.isNumeric)
    mpv.automaticCrop = false
    for _ in 0..<60 where model.image?.height != 720 {
      model.draw()
      try await Task.sleep(for: .milliseconds(16))
    }
    #expect(model.image?.height == 720)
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
      let current = PlayerModel(client: client, downloads: nil)
      current.engine = "mpv"
      current.info = info
      current.ended = true
      let warm = PlayerModel(client: client, downloads: nil)
      warm.engine = "mpv"
      warm.info = info
      current.warm = warm
      current.nextID = next.id
      let screen = PlayerScreen(
        client: client, clip: clip, episodes: [clip, next], mode: "auto",
        model: current, playMode: mode)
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
    model.engine = "mpv"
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
  @Test func outputControlsChooseCadenceWithinDisplayLimits() {
    #expect(FrameCadence.preferred(fps: 24, speed: 1, maximum: 120) == 120)
    #expect(FrameCadence.preferred(fps: 24, speed: 1, maximum: 60) == 48)
    #expect(FrameCadence.preferred(fps: 25, speed: 2, maximum: 60) == 50)
    #expect(FrameCadence.preferred(fps: .nan, speed: 1, maximum: 60) == 60)
    #expect(FrameCadence.preferred(fps: 60, speed: 2, maximum: 60) == 60)
    if let route = AudioRoute.current() {
      #expect(!route.name.isEmpty && route.channels > 0)
    }
  }
#endif

#if os(macOS)
  @Test @MainActor func displayLinkRebindsAndReleasesHiddenSurface() async throws {
    let client = PlaybackClient(address: "file:///offline")
    let model = PlayerModel(client: client, downloads: nil)
    guard let mpv = MPV(muted: true) else { return }
    model.mpv = mpv
    model.engine = "mpv"
    var info = SessionInfo()
    info.fps = 24
    info.duration = 60
    model.info = info
    let surface = PlaybackDisplayLink.Surface()
    surface.bind(model, fps: 24, speed: 1)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 320, height: 180),
      styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = surface
    surface.bind(model, fps: 30, speed: 1.5)
    mpv.lastDisplayTick = .now
    model.paused = false
    model.drawWithoutDisplayLink()
    window.contentView = nil
    #expect(mpv.lastDisplayTick == nil)
    model.paused = true
    try await render(PlaybackDisplayLink(model: model))
    let screen = PlayerScreen(
      client: client, clip: Clip(), episodes: [], mode: "auto", model: model)
    try await render(screen.shortcutEditor)
    #expect(await client.measureNetwork(info) == "无法完成测速")
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func playbackServiceProbeMeasuresBytesAndRoundTrip() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let info = try await client.start(try #require(env["MYMEDIA_ITEM"]), engine: "mpv")
    let sample = try await client.probe(info, head: true)
    #expect(sample.bytes == 0 && sample.seconds > 0)
    #expect(await client.measureNetwork(info).contains("Mbps"))
    await client.close(info.session)
  }
#endif

#if os(macOS)
  @Test @MainActor func libmpvCacheRespectsByteLimitsAsThroughputChanges() throws {
    guard let player = MPV(muted: true) else { return }
    let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
    var info = SessionInfo()
    info.bitrate = 8_000_000
    model.info = info
    model.limit = 32
    model.mpv = player
    for mode in ["memory", "disk", "hybrid"] {
      model.cache = mode
      for (mbps, speed, target) in [(40, 1.0, 18.0), (6, 1.0, 26.2144), (40, 0.5, 9.0)] {
        model.throughput = Double(mbps) * 1_000_000
        model.setRate(speed)
        model.configureMPV(player)
        let forward = player.number("demuxer-max-bytes")
        let back = player.number("demuxer-max-back-bytes")
        #expect(forward == 25 * 1_048_576)
        #expect(back == Double(mode == "disk" ? 1 : 6) * 1_048_576)
        #expect(forward + back <= 32 * 1_048_576)
        #expect(player.text("cache-on-disk") == (mode == "memory" ? "no" : "yes"))
        #expect(abs(player.number("cache-secs") - target) < 0.001)
      }
    }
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
