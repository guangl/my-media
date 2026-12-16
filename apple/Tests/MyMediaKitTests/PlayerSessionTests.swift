import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AVKit
  import SwiftUI
#endif

#if os(macOS)
  @Test @MainActor func videoToolboxSDRAndHighBitDepthFramesUseMatchingPixelWidths() {
    for format in ["nv12", "yuv420p"] {
      #expect(!MPV.needsWidePixels(format: format, transfer: "bt.1886"))
    }
    for format in ["p010", "yuv420p12le", "p016le", "yuv444p14le"] {
      #expect(MPV.needsWidePixels(format: format, transfer: nil))
    }
    for transfer in ["pq", "hlg"] {
      #expect(MPV.needsWidePixels(format: "nv12", transfer: transfer))
    }
  }

  @Test @MainActor func sessionControlsRespectGapsAndTrackOrder() {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var first = Clip()
    first.id = "a"
    first.playable = true
    first.episode = "1"
    var third = first
    third.id = "b"
    third.episode = "3"
    let screen = PlayerScreen(client: client, clip: first, episodes: [first, third], mode: "auto")
    #expect(screen.neighbor(1) == nil)
    #expect(PlayerScreen.playbackTime(63) == "01:03")
    #expect(PlayerScreen.playbackTime(3663) == "1:01:03")
    var info = SessionInfo()
    info.tracks = ["audio · eng", "audio · jpn"]
    let track = SessionTrack("aid", value: "2", info: info, offline: false)
    info.tracks = ["audio · aac jpn", "audio · eng"]
    #expect(track.resolve("aid", info: info, offline: false, native: false) == "1")
    info.tracks = ["audio · eng"]
    #expect(track.resolve("aid", info: info, offline: false, native: false) == nil)
  }

  @Test @MainActor func nativeTrackOptions() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:8787")
    let model = PlayerModel(client: client)
    var info = SessionInfo()
    info.duration = 3600
    info.bitrate = 12_000_000
    info.mode = "audio"
    info.reason = "仅将音轨转换为 AAC"
    info.tracks = [
      "video · hevc", "audio · dts jpn", "audio · ac3 chi", "subtitle · ass chi",
      "subtitle · hdmv_pgs_subtitle chi",
    ]
    model.info = info
    model.audio = "2"
    model.track("sid", value: "1")
    var clip = Clip()
    clip.title = "示例影片"
    clip.technical = "HEVC · 3840 × 2160"
    let screen = PlayerScreen(client: client, clip: clip, episodes: [], mode: "auto", model: model)
    #expect(screen.transportLabel(info) == "仅转音轨 · 仅将音轨转换为 AAC")
    var direct = SessionInfo()
    direct.mode = "direct"
    #expect(screen.transportLabel(direct) == "原画直放")
    try await render(
      screen.desktopControls(info, showing: .diagnostics).background(.black).preferredColorScheme(
        .dark),
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_DIAGNOSTICS_SCREENSHOT"])
    try await render(
      screen.options, snapshot: ProcessInfo.processInfo.environment["MYMEDIA_OPTIONS_SCREENSHOT"])
  }

  @Test @MainActor func temporaryPlaybackControlsFollowSidecarsAndHandleUnavailableTracks() {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    var info = SessionInfo()
    info.tracks = ["subtitle · dvb_subtitle chi", "audio · jpn"]
    info.sidecars = ["first.srt", "second.srt"]
    let external = SessionTrack("sid", value: info.sidecarKey(1), info: info, offline: false)
    let image = SessionTrack("sid", value: "1", info: info, offline: false)
    info.sidecars.reverse()
    #expect(external.resolve("sid", info: info, offline: false, native: true) == info.sidecarKey(0))
    #expect(external.resolve("sid", info: info, offline: true, native: true) == nil)
    #expect(image.resolve("sid", info: info, offline: false, native: true) == nil)
    #expect(image.resolve("sid", info: info, offline: false, native: false) == "1")
    var controls = SessionControls()
    controls.rate = 1.75
    controls.tracks["aid"] = SessionTrack("aid", value: "no", info: info, offline: false)
    controls.tracks["sid"] = SessionTrack("sid", value: "no", info: info, offline: false)
    controls.apply(to: model)
    #expect(model.speed == 1.75 && model.audio == "auto")
    model.info = info
    controls.apply(to: model)
    #expect(model.audio == "no" && model.subtitle == "no")
    controls.tracks["sid"] = SessionTrack("sid", value: "auto", info: info, offline: false)
    controls.apply(to: model)
    #expect(model.subtitle == "auto")
    model.info = nil
    model.close()
  }

  @Test @MainActor func discQueuesStayInFolderAndWrapWhenLooping() {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var first = Clip()
    first.id = "one"
    first.path = "/movie/BDMV/STREAM/00001.m2ts"
    first.playable = true
    first.episode = "1"
    var second = first
    second.id = "two"
    second.path = "/movie/BDMV/STREAM/00002.m2ts"
    second.episode = "2"
    var other = first
    other.path = "/other/VIDEO_TS/03.VOB"
    other.id = "other"
    let screen = PlayerScreen(
      client: client, clip: first, episodes: [second, other, first],
      mode: "auto", playMode: "loop", exactVersion: true)
    #expect(screen.queue.map(\.id) == ["one", "two"])
    #expect(screen.neighbor(-1)?.id == "two")
    #expect(screen.neighbor(1)?.id == "two")
    #expect(screen.canPickEpisode)
    let missing = PlayerScreen(client: client, clip: other, episodes: [first], mode: "auto")
    #expect(missing.neighbor(1) == nil)
  }

  @Test @MainActor func playerPanelsAndShortcutSettingsRenderWithAnEpisodeQueue() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    var info = SessionInfo()
    info.duration = 3600
    info.discTitles = ["00001", "00002"]
    info.discAngles = 3
    info.mode = "remux"
    model.info = info
    model.paused = false
    model.pending = true
    var first = Clip()
    first.id = "one"
    first.title = "第一集"
    first.episode = "1"
    first.playable = true
    var second = first
    second.id = "two"
    second.episode = "2"
    let screen = PlayerScreen(
      client: client, clip: first, episodes: [first, first, second],
      mode: "auto", model: model)
    #expect(screen.queue.map(\.id) == ["one", "two"])
    #expect(screen.transportLabel(info) == "仅换封装 · 进度待同步")
    model.trackError = "原盘标题不可用"
    model.switchTitle("unknown")
    model.switchAngle(4)
    #expect(model.trackError == "原盘标题不可用" && !model.switchingAudio)
    model.ended = true
    model.resetTitle()
    #expect(!model.ended && model.image == nil)
    model.switchingAudio = true
    for panel in [PlaybackPanel.segment, .picture, .details, .diagnostics] {
      try await render(screen.desktopControls(info, showing: panel))
    }
    try await render(screen.shortcutEditor)
    try await render(ZStack { screen.phoneControls }.frame(width: 844, height: 390))
    try await render(screen.phonePanel(info))
    model.info = nil
    model.close()
  }
#endif

@Test func segmentLoopRequiresOrderedFiniteBounds() {
  var segment = SegmentLoop()
  segment.begin(.nan)
  segment.finish(30)
  #expect(segment.start == nil)
  segment.begin(2)
  segment.finish(2.2)
  #expect(segment.end == nil)
  segment.finish(6)
  #expect(segment.rewind(at: 5.9, ended: false) == nil)
  #expect(segment.rewind(at: 6, ended: false) == 2)
  #expect(segment.rewind(at: 5.9, ended: true) == 2)
  segment.begin(8)
  #expect(segment.rewind(at: 12, ended: false) == nil)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"] != nil))
  @MainActor func replaySegmentAtDoubleSpeed() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"])
    let mpv = try #require(MPV(muted: true))
    let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
    let start = ContinuousClock.now
    model.mpv = mpv
    var info = SessionInfo()
    info.duration = 15
    model.info = info
    try mpv.load(URL(fileURLWithPath: path), start: 0)

    func awaitPosition(_ range: Range<Double>) async throws {
      for _ in 0..<150 {
        model.draw()
        if model.image != nil, range.contains(mpv.number("time-pos")) { return }
        try await Task.sleep(for: .milliseconds(20))
      }
      throw URLError(.timedOut)
    }

    try await awaitPosition(0..<3)
    model.setRate(2)
    model.pause(false)
    var mark = PlaybackPoint()
    mark.start = 5
    mark.end = 6
    model.seekToPoint(mark)
    #expect(mpv.number("speed") == 2)
    // Advance the model clock only at B. No server or progress journal is needed.
    for round in 1...2 {
      try await awaitPosition(5..<6)
      try await awaitPosition(6..<7)
      model.tick(now: start.advanced(by: .seconds(round)))
      try #require(model.current == 5)
    }
    try await awaitPosition(5..<6)
    mark.start = 10
    mark.end = 0
    model.seekToPoint(mark)
    try await awaitPosition(10..<12)
    #expect(model.loop.start == nil && model.loop.end == nil)
  }
#endif
