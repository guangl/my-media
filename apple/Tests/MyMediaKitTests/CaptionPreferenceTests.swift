import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import AVFoundation
  import MediaPlayerCore
  import SwiftUI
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
    try #require(staged.paused && staged.info != nil && staged.native.currentItem != nil)
    model.throughput = 6_000_000
    model.prefetch(next)
    #expect(model.warm == nil && staged.native.currentItem == nil)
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

@Test @MainActor func subtitleRateStaysWithinSupportedRange() {
  #expect(CaptionSettings.validRate(0) == 0.5)
  #expect(CaptionSettings.validRate(1.025) == 1.025)
  #expect(CaptionSettings.validRate(.nan) == 1)
  #expect(CaptionSettings.validRate(3) == 2)
}

@Test func defaultCaptionsHaveClearBackgroundAndScaleTheirOutline() {
  #if os(macOS)
    #expect(CaptionAppearance.size == 32)
  #else
    #expect(CaptionAppearance.size == 24)
  #endif
  #expect(CaptionAppearance.backgroundOpacity == 0)
  #expect(!CaptionAppearance.shadow)
  #expect(CaptionAppearance.outlineWidth(for: 12) == 1)
  #expect(CaptionAppearance.sizeRange == 12...60)
  #expect(CaptionAppearance.outlineWidth(for: CaptionAppearance.size) > 1)
  #expect(CaptionAppearance.outlineWidth(for: 40) == 2 * CaptionAppearance.outlineWidth(for: 20))
}

@Test func managedSubtitleIgnoresSavedClientChoices() throws {
  let name = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: name))
  defer { defaults.removePersistentDomain(forName: name) }
  let prefs = TrackPreferences(Clip(), server: "test", defaults: defaults)
  defaults.set("英语", forKey: "language.sid")
  var info = SessionInfo()
  info.tracks = ["subtitle · ass eng", "subtitle · ass chs"]
  info.sidecars = ["episode.zh-CN.ass"]
  info.subtitleMode = "zh"
  info.subtitle = info.sidecarKey(0)
  #expect(info.subtitle == "external-0-reVgSh4JvO1791D/wcSJIKjdRdSrlGVqnQ3VUANEP+U=")
  #expect(prefs.apply(to: info, offline: false, native: true).subtitle == info.subtitle)
  info.subtitle = "2"
  #expect(prefs.apply(to: info, offline: true, native: false).subtitle == "2")
  info.subtitleMode = "off"
  #expect(prefs.apply(to: info, offline: false, native: true).subtitle == "no")
}

#if os(macOS)
  @Test @MainActor func captionPreviewKeepsStoredValuesAndDoesNotReplacePlayingText() async throws {
    let domain = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: domain))
    defer { defaults.removePersistentDomain(forName: domain) }
    defaults.set(28.0, forKey: "captionSize")
    defaults.set(1.25, forKey: "captionRate")
    try await render(
      Form { CaptionSettings() }
        .frame(width: 600, height: 750)
        .defaultAppStorage(defaults))
    #expect(defaults.double(forKey: "captionSize") == 28)
    #expect(defaults.double(forKey: "captionRate") == 1.25)
  }
#endif

#if os(macOS)
  @Test func floatingMacBarReservesSpaceBeyondOldBottomThreshold() {
    let bar = CGSize(width: 640, height: 87)
    let layout = ControlBarPlacement(canvas: CGSize(width: 1434, height: 837), bar: bar)
    for vertical in [0.84, 1.0] {
      let point = layout.position(anchor: CGPoint(x: 0.5, y: vertical), translation: .zero)
      let inset = layout.captionInset(at: point, barHeight: bar.height)
      #expect(923 - inset == 68 + point.y - 12)
    }
    #expect(layout.captionInset(at: .zero, barHeight: bar.height) == 0)
  }

  @Test @MainActor func scriptCaptionPixelsClearBothPlayerFooters() throws {
    func bottom(_ inset: CGFloat, tag: String = "", height: CGFloat = 360) throws -> Int {
      let line = "[Events]\nDialogue: 0,0:00:01.00,0:00:04.00,Default,,0,0,0,,\(tag)本地字幕\n"
      let window = try SubtitleWindow.sidecar(Data(line.utf8), name: "track-0.chi.ass")
      let renderer = ImageRenderer(
        content: ScriptCaptions(window: window, time: 2, video: CGSize(width: 640, height: 360))
          .environment(\.captionClearance, inset).frame(width: 640, height: height))
      let image = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
      for row in (0..<Int(height)).reversed() {
        for column in stride(from: 260, through: 380, by: 3) {
          if let pixel = image.colorAt(x: column, y: row), pixel.alphaComponent > 0.1 { return row }
        }
      }
      throw URLError(.cannotDecodeContentData)
    }
    #expect(try bottom(0) > 320)
    #expect(try bottom(110) <= 250)
    #expect(try bottom(CaptionAppearance.phoneClearance(footer: 120)) <= 228)
    #expect(try bottom(132, tag: "{\\an8}") == bottom(0, tag: "{\\an8}"))
    #expect(try bottom(132, height: 800) == bottom(0, height: 800))
  }

  @Test @MainActor func bitmapDialogueCanGrowWithoutScalingSigns() throws {
    func frame(y center: CGFloat) throws -> CGImage {
      try #require(
        ImageRenderer(
          content: Color.white.frame(width: 100, height: 14)
            .position(x: 160, y: center).frame(width: 320, height: 180)
        ).cgImage)
    }
    let strip = try #require(CaptionFrame.dialogueStrip(frame(y: 160)))
    #expect((100...115).contains(strip.width))
    #expect((14...24).contains(strip.height))
    #expect(try CaptionFrame.dialogueStrip(frame(y: 25)) == nil)
  }

  @Test @MainActor func bitmapCaptionPixelsStayAboveControls() throws {
    let source = try #require(
      ImageRenderer(content: Color.white.frame(width: 160, height: 90)).cgImage)
    let renderer = ImageRenderer(
      content: CaptionFrame(image: source).environment(\.captionClearance, 80)
        .frame(width: 320, height: 180))
    let bitmap = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
    #expect(bitmap.colorAt(x: 160, y: 90)?.alphaComponent == 1)
    #expect(bitmap.colorAt(x: 160, y: 110)?.alphaComponent == 0)
  }
#endif

@Test func landscapeTransportLeavesSpaceForCaptionsAboveFooter() {
  for height: CGFloat in [320, 360, 414] {
    let lift = CaptionAppearance.phoneTransportLift(height: height, footer: 116)
    let bottom = height / 2 - lift + 32
    #expect(bottom + 32 <= height - CaptionAppearance.phoneClearance(footer: 116))
  }
  #expect(CaptionAppearance.phoneTransportLift(height: 800, footer: 116) == 0)
}

@Test func scrubPreviewLeavesRoomForDialogueAndControls() {
  #expect(PlayerScrub.previewHeight(available: 859, clearance: 237) == 135)
  #expect(PlayerScrub.previewHeight(available: 296, clearance: 128) == 68)
  #expect(PlayerScrub.previewHeight(available: 210, clearance: 128) == 0)
}
