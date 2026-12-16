import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AVFoundation
#endif

@Test func seriesTrackPreferencesSurviveReorderedTracksAndSkipCommentary() throws {
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  var clip = Clip()
  clip.libraryID = "lib"
  clip.series = "作品"
  var info = SessionInfo()
  info.tracks = ["audio · aac eng", "audio · aac jpn", "subtitle · ass chi"]
  let first = TrackPreferences(clip, server: "one", defaults: defaults)
  first.remember("aid", value: "2", info: info, offline: false)
  first.remember("sid", value: "1", info: info, offline: false)
  clip.episode = "2"
  info.tracks = [
    "audio · aac jpn commentary", "audio · aac eng", "audio · flac jpn",
    "subtitle · ass chi SDH", "subtitle · ass eng",
  ]
  info.sidecars = ["S01E02.chs.srt", "Group.S01E02.chs.ass"]
  defaults.set("Group", forKey: "captionGroup")
  let next = TrackPreferences(clip, server: "one", defaults: defaults)
  let selected = next.apply(to: info, offline: false, native: true)
  #expect(selected.audio == "3")
  #expect(selected.subtitle == info.sidecarKey(1))
  next.remember("sid", value: "no", info: info, offline: false)
  #expect(next.apply(to: info, offline: false, native: true).subtitle == "no")
  let other = TrackPreferences(clip, server: "two", defaults: defaults)
  #expect(other.apply(to: info, offline: false, native: true).audio.isEmpty)
  #expect(TrackPreferences.language("audio · aac chi 粤语") == "粤语")
}

@Test @MainActor func manualCaptionsAreSingleTrackAndUseRateAndDelay() async throws {
  let url = URL.temporaryDirectory.appending(path: UUID().uuidString + ".srt")
  defer { try? FileManager.default.removeItem(at: url) }
  try Data("1\n00:00:01,000 --> 00:00:02,000\n简体\nEnglish\n".utf8).write(to: url)
  let window = try await SubtitleWindow.imported(from: url)
  let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
  let importer = CaptionImport()
  await importer.open(url, in: model)
  #expect(model.subtitle == "no" && model.importedCaptions?.cues.count == window.cues.count)
  await importer.open(url.appendingPathExtension("bad"), in: model)
  #expect(!importer.failure.isEmpty)
  model.current = 1.25
  model.captionRate = 2
  model.subtitleDelay = 500
  #expect(window.text(at: model.subtitleTime) == "简体\nEnglish")
  model.track("sid", value: "1")
  #expect(model.importedCaptions == nil && model.subtitle == "1")
  try Data().write(to: url)
  await #expect(throws: URLError.self) { try await SubtitleWindow.imported(from: url) }
}

@Test func captionScriptConversionKeepsBilingualLines() {
  #expect(CaptionScript.simplified.convert("簡體\nEnglish") == "简体\nEnglish")
  #expect(CaptionScript.traditional.convert("简体") == "簡體")
  #expect(CaptionScript.device.convert("简体", locale: Locale(identifier: "zh-Hant")) == "簡體")
  #expect(CaptionScript.device.convert("简体", locale: Locale(identifier: "en")) == "简体")
  #expect(CaptionScript.original.convert("預覽") == "預覽")
}

@Test func pictureRotationPreservesAspectAndFillCrops() {
  let view = CGSize(width: 1600, height: 900)
  let video = CGSize(width: 800, height: 600)
  var picture = PictureSettings()
  #expect(picture.scale(view: view, video: video) == 1)
  picture.fill = true
  #expect(abs(picture.scale(view: view, video: video) - 4.0 / 3.0) < 0.001)
  picture.angle = 90
  picture.fill = false
  #expect(picture.scale(view: view, video: video) == 0.75)
  picture.zoom = 2
  #expect(picture.scale(view: view, video: video) == 1.5)
  #expect(picture.scale(view: .zero, video: .zero) == 2)
}

#if os(macOS)
  @Test @MainActor func bridgeReadsPropertyAndRejectsMissingKeys() {
    guard let engine = MPV(muted: true) else { return }
    #expect(engine.text("mpv-version")?.isEmpty == false)
    #expect(engine.text("unknown-mymedia-property") == nil)
  }
#endif

@Test @MainActor func selectsStoredAndDeflatedCaptionsWithoutExtractingFiles() async throws {
  // Two SRT members (deflate and store) plus an ignored cover.
  let bytes = try #require(
    Data(
      base64Encoded: """
        UEsDBBQAAAgIAAAAIQD4dBbDJgAAAC0AAAARAAAA5a2X5bmVL+eugOS9ky5zcnQz5DIwsAIhQx0DAwMF
        XV07BaiAMUiA62lb69OtPc+mtT+bs4YLAFBLAwQUAAAAAAAAACEAOi3+NCgAAAAoAAAACwAAAEVuZ2xp
        c2guc3J0MQowMDowMDowMSwwMDAgLS0+IDAwOjAwOjAzLDAwMApFbmdsaXNoClBLAwQUAAAAAAAAACEA
        uu2CiicAAAAnAAAACQAAAGNvdmVyLmpwZzEKMDA6MDA6MDEsMDAwIC0tPiAwMDowMDowMywwMDAKdW51
        c2VkClBLAQIUAxQAAAgIAAAAIQD4dBbDJgAAAC0AAAARAAAAAAAAAAAAAACAAQAAAADlrZfluZUv566A
        5L2TLnNydFBLAQIUAxQAAAAAAAAAIQA6Lf40KAAAACgAAAALAAAAAAAAAAAAAACAAVUAAABFbmdsaXNo
        LnNydFBLAQIUAxQAAAAAAAAAIQC67YKKJwAAACcAAAAJAAAAAAAAAAAAAACAAaYAAABjb3Zlci5qcGdQ
        SwUGAAAAAAMAAwCvAAAA9AAAAAAA
        """, options: .ignoreUnknownCharacters))
  let importer = CaptionImport()
  let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
  let file = URL.temporaryDirectory.appending(path: UUID().uuidString + ".zip")
  defer { try? FileManager.default.removeItem(at: file) }
  try bytes.write(to: file)
  await importer.open(file, in: model)
  let archive = try #require(importer.archive)
  await importer.select(archive.entries[1], in: model)
  #expect(importer.failure.isEmpty && model.importedCaptions?.text(at: 2) == "English")
  #expect(archive.entries.map(\.name) == ["字幕/简体.srt", "English.srt"])
  let first = try await archive.load(archive.entries[0])
  let second = try await archive.load(archive.entries[1])
  #expect(first.text(at: 2) == "内嵌文本")
  #expect(second.text(at: 2) == "English")
  var corrupt = bytes
  corrupt[archive.entries[0].id + 16] ^= 1
  try corrupt.write(to: file)
  await importer.open(file, in: model)
  let damaged = try #require(importer.archive)
  await importer.select(damaged.entries[0], in: model)
  #expect(!importer.failure.isEmpty && model.importedCaptions?.text(at: 2) == "English")
  await #expect(throws: URLError.self) { try await damaged.load(damaged.entries[0]) }
  #expect(throws: URLError.self) { try CaptionArchive(data: bytes.dropLast(10)) }
}

@Test @MainActor func continuousDiscPlaybackStaysWithinDirectoryAndTitle() {
  func part(_ path: String, season: String = "1") -> Clip {
    var clip = Clip()
    clip.path = path
    clip.id = path
    clip.playable = true
    clip.season = season
    clip.episode = "1"
    return clip
  }
  let first = part("/A/VIDEO_TS/VTS_01_1.VOB")
  let second = part("/A/VIDEO_TS/VTS_01_2.VOB")
  let player = PlayerScreen(
    client: PlaybackClient(address: ""), clip: first,
    episodes: [
      second, part("/B/VIDEO_TS/VTS_01_1.VOB"), first,
      part("/A/VIDEO_TS/VTS_02_1.VOB", season: "2"),
    ],
    mode: "auto")
  #expect(player.queue == [first, second])
}

@Test func blackBarsRequireStableBrightFramesAndReleaseAtFullFrame() {
  var data = Data(repeating: 0, count: 128 * 96 * 4)
  #expect(BlackBars.measure(data, width: 128, height: 96) == nil)
  for row in 12..<84 {
    for column in 8..<120 { data[(row * 128 + column) * 4] = 180 }
  }
  let measured = BlackBars.measure(data, width: 128, height: 96)
  #expect(measured == BlackBars(horizontal: 6, vertical: 10))
  var detector = BarDetector()
  detector.update(measured)
  #expect(detector.bars == BlackBars())
  detector.update(measured)
  #expect(detector.bars == measured)
  detector.update(nil)
  #expect(detector.bars == measured)
  detector.update(BlackBars())
  #expect(detector.bars == BlackBars())
}

@Test func externalAudioPreferencesSurviveRenumbering() throws {
  var info = SessionInfo()
  info.tracks = ["video · h264", "audio · aac eng"]
  info.externalAudio = ["外挂 · Orbit.yue.flac", "外挂 · Orbit.jpn.m4a"]
  info.audio = info.savedAudio("2")
  #expect(info.audio.hasPrefix("companion-"))
  info.externalAudio.reverse()
  #expect(info.restoredAudio(offline: false) == "3")
  #expect(info.restoredAudio(offline: true) == "auto")
  #expect(info.savedAudio("1") == "1")
  info.externalAudio.removeLast()
  #expect(info.restoredAudio(offline: false) == "auto")
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  defaults.set("日语", forKey: "language.aid")
  let prefs = TrackPreferences(Clip(), server: "example", defaults: defaults)
  #expect(prefs.apply(to: info, offline: false, native: true).audio == "2")
  #expect(prefs.apply(to: info, offline: true, native: true).audio == "auto")
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_ITEM"] != nil))
  @MainActor func livePlaybackCompanionAudio() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let item = try #require(env["MYMEDIA_ITEM"])
    let client = PlaybackClient(address: address)
    let info = try await client.start(item, engine: "mpv")
    let mpv = try #require(MPV(muted: true))
    let video = try client.mediaURL(info)
    try #require(info.externalAudio.count == 1)
    try mpv.audioFiles(info.companionURLs(for: video))
    mpv.set("aid", "2")
    try mpv.load(video, start: 0)
    for _ in 0..<200 {
      _ = mpv.frame()
      if mpv.text("audio-codec-name") == "flac" { break }
      try await Task.sleep(for: .milliseconds(25))
    }
    #expect(mpv.text("audio-codec-name") == "flac")
    #expect(mpv.number("aid") == 2)
    mpv.set("aid", "1")
    #expect(mpv.number("aid") == 1)
    let ass = try #require(info.sidecars.firstIndex(where: { $0.hasSuffix(".ass") }))
    #expect(info.nativeCaption(ass) == "ass")
    #expect(info.nativeCaption(99) == nil)
    try await info.installCaption(ass, ext: "ass", client: client, mpv: mpv)
    #expect(mpv.number("sid") > 0)
    #expect(mpv.text("current-tracks/sub/external") == "yes")
    mpv.removeCaption()
    #expect(mpv.number("sid") < 1)
    let cached = try await URLSession.shared.data(from: info.sidecarURL(ass, client: client)).0
    try await info.installCaption(
      ass, ext: "ass", client: PlaybackClient(address: "http://127.0.0.1:1"), mpv: mpv,
      cached: cached)
    #expect(mpv.text("current-tracks/sub/external") == "yes")
    mpv.removeCaption()
    #expect(mpv.number("sid") < 1)
    try mpv.audioFiles([])
    await client.close(info.session)
  }
#endif

@Test func captionPrioritiesUseSelectedAudioAndRecoverWhenLanguagesDisappear() throws {
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  var clip = Clip()
  clip.series = "作品"
  let prefs = TrackPreferences(clip, server: "one", defaults: defaults)
  defaults.set("粤语", forKey: "language.aid")
  defaults.set("日语", forKey: "fallback.aid")
  defaults.set("韩语", forKey: "language.sid")
  defaults.set("中文", forKey: "fallback.sid")
  defaults.set("Group", forKey: "captionGroup")
  var info = SessionInfo()
  info.tracks = [
    "audio · aac eng", "audio · flac yue 導演評論", "audio · aac jpn",
    "subtitle · ass eng", "subtitle · ass jpn 聽障", "subtitle · ass jpn",
    "subtitle · ass chi",
  ]
  info.sidecars = ["Group.中英雙語.srt", "Group.ko.hearing_impaired.srt"]
  let fallback = prefs.apply(to: info, offline: false, native: true)
  #expect(fallback.audio == "3")
  #expect(fallback.subtitle == info.sidecarKey(0))
  #expect(prefs.apply(to: info, offline: true, native: true).subtitle == "4")

  defaults.set(true, forKey: "captionFollowAudio")
  #expect(prefs.apply(to: info, offline: false, native: true).subtitle == "3")
  let recovered = prefs.apply(to: info, offline: false, native: true, forcedAudio: "1")
  #expect(recovered.audio == "1" && recovered.subtitle == "1")
  prefs.remember("sid", value: info.sidecarKey(0), info: info, offline: false)
  info.sidecars = ["Group.简体中文.ass"]
  #expect(prefs.apply(to: info, offline: false, native: false).subtitle == info.sidecarKey(0))
  info.sidecars = []
  info.tracks.removeLast()
  #expect(prefs.apply(to: info, offline: false, native: true).subtitle == "3")
  prefs.remember("sid", value: "no", info: info, offline: false)
  #expect(prefs.apply(to: info, offline: false, native: true).subtitle == "no")
}

@Test @MainActor func nextEpisodeYieldsWhenThroughputDropsBeforeBufferRunsOut() throws {
  let current = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  defer { current.endPreload() }
  var clip = Clip()
  clip.id = "next"
  var info = SessionInfo()
  info.duration = 120
  info.bitrate = 8_000_000
  current.info = info
  current.paused = false
  current.cache = "hybrid"
  current.current = 98
  current.buffer = 12
  current.throughput = 40_000_000
  current.prefetch(clip)
  let pending = try #require(current.warmTask)
  #expect(current.warm?.limit == 32 && current.warm?.cache == current.cache)
  current.throughput = 6_000_000
  current.prefetch(clip)
  #expect(current.warm == nil && pending.isCancelled)
  current.throughput = 40_000_000
  current.prefetch(clip)
  #expect(current.warm != nil)
  current.setRate(2, boost: true)
  current.prefetch(clip)
  #expect(current.warm == nil)
  current.current = 110
  current.throughput = 0
  current.prefetch(clip)
  #expect(current.warm != nil)
  current.current = 119.5
  current.buffer = 0.5
  current.prefetch(clip)
  #expect(current.warm != nil)
  current.prefetch(nil)
  #expect(current.warm == nil && current.nextID.isEmpty)
  current.current = 98
  current.buffer = 17
  current.throughput = 10_000_000
  current.info?.bitrate = 0
  current.prefetch(clip)
  #expect(current.warm == nil)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_CUT"] != nil))
  @MainActor func livePlaybackRapidNativeSeeks() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    for (key, mode) in [
      ("MYMEDIA_ITEM", "direct"), ("MYMEDIA_ALT", "remux"), ("MYMEDIA_CUT", "audio"),
    ] {
      let info = try await client.start(try #require(env[key]), engine: "apple")
      try #require(info.mode == mode)
      let url = try client.mediaURL(info)
      let preview = url.deletingLastPathComponent().appending(path: "6.jpg")
      let (bytes, response) = try await URLSession.shared.data(from: preview)
      #expect(response.mimeType == "image/jpeg" && bytes.starts(with: [255, 216]))
      let chapter = try #require(info.chapters.first { $0.title == "返回" })
      #expect(chapter.seconds == 6)
      let model = PlayerModel(client: client, downloads: nil)
      model.info = info
      model.native.isMuted = true
      let item = AVPlayerItem(url: url)
      model.native.replaceCurrentItem(with: item)
      for _ in 0..<250 where item.status == .unknown {
        try await Task.sleep(for: .milliseconds(30))
      }
      try #require(item.status == .readyToPlay)
      let started = ContinuousClock.now
      for target in [1, 9, 3, 10, 2, chapter.seconds] {
        model.seek(target)
      }
      for _ in 0..<300 {
        let time = model.native.currentTime().seconds
        if abs(time - chapter.seconds) < 0.1, item.isPlaybackLikelyToKeepUp { break }
        try await Task.sleep(for: .milliseconds(20))
      }
      let final = model.native.currentTime().seconds
      print("rapid seek", mode, final, started.duration(to: .now))
      #expect(abs(final - chapter.seconds) < 0.1)
      // Drop the current AVPlayer item while its final seek is still pending
      // in the model and advance the watchdog past the seven-second deadline.
      model.native.replaceCurrentItem(with: nil)
      model.pause(false)
      model.tick(now: .now + .seconds(8))
      #expect(model.native.currentItem != nil && model.native.currentItem !== item)
      #expect(model.native.currentItem?.audioTimePitchAlgorithm == .spectral)
      for _ in 0..<250 where model.native.currentTime().seconds < 6.3 {
        try await Task.sleep(for: .milliseconds(20))
      }
      #expect((6.3..<8).contains(model.native.currentTime().seconds))
      model.native.replaceCurrentItem(with: nil)
      await client.close(info.session)
    }
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_ALT"] != nil))
  @MainActor func livePlaybackReleasesPreloadedDecoderOnBandwidthDrop() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    var next = Clip()
    next.id = try #require(env["MYMEDIA_ALT"])
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.endPreload() }
    var info = SessionInfo()
    info.bitrate = 8_000_000
    info.duration = 120
    model.info = info
    model.paused = false
    model.current = 98
    model.buffer = 12
    model.throughput = 40_000_000
    model.prefetch(next)
    await model.warmTask?.value
    let staged = try #require(model.warm)
    try #require(staged.paused && staged.info != nil && staged.mpv != nil)
    model.throughput = 6_000_000
    model.prefetch(next)
    #expect(model.warm == nil && staged.mpv == nil)
  }
#endif

@Test func automaticChineseTracksPreferSimplifiedAndRespectRestoredChoices() throws {
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  let preferences = TrackPreferences(Clip(), server: "test", defaults: defaults)
  var info = SessionInfo()
  info.audio = "auto"
  info.subtitle = "auto"
  info.tracks = [
    "audio · aac jpn", "audio · aac chi commentary", "audio · aac cmn",
    "subtitle · subrip chi · 繁體中文", "subtitle · subrip chi · 简体中文",
  ]
  for native in [true, false] {
    let selected = preferences.apply(to: info, offline: false, native: native)
    #expect(selected.audio == "3")
    #expect(selected.subtitle == "2")
  }
  info.tracks.removeLast()
  #expect(preferences.apply(to: info, offline: false, native: false).subtitle == "1")
  info.sidecars = ["Episode.zh-Hans.srt"]
  #expect(preferences.apply(to: info, offline: false, native: true).subtitle == info.sidecarKey(0))
  info.subtitle = "no"
  info.audio = "1"
  let restored = preferences.apply(to: info, offline: false, native: false)
  #expect(restored.subtitle == "no")
  #expect(restored.audio == "1")
}

@Test func defaultCaptionsHaveClearBackgroundAndScaleTheirOutline() {
  #expect(CaptionAppearance.backgroundOpacity == 0)
  #expect(!CaptionAppearance.shadow)
  #expect(CaptionAppearance.outlineWidth(for: 12) == 1)
  #expect(CaptionAppearance.outlineWidth(for: CaptionAppearance.size) > 1)
  #expect(CaptionAppearance.outlineWidth(for: 40) == 2 * CaptionAppearance.outlineWidth(for: 20))
}
