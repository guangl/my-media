import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AVKit
  import AppKit
  import SwiftUI
#endif

#if os(macOS)

  @Test @MainActor func phoneButtonFeedbackKeepsItsFullTargetWhenPressed() throws {
    for size: CGFloat in [44, 48, 64] {
      func sample(pressed: Bool, enabled: Bool) throws -> CGFloat {
        let renderer = ImageRenderer(
          content: Color.clear.frame(width: 12, height: 12)
            .modifier(PhonePressFeedback(pressed: pressed, size: size))
            .disabled(!enabled))
        let image = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
        #expect(image.size == CGSize(width: size, height: size))
        return try #require(image.colorAt(x: Int(size / 2), y: 6)).alphaComponent
      }
      #expect(try sample(pressed: false, enabled: true) == 0)
      #expect(try sample(pressed: true, enabled: true) > 0.2)
      #expect(try sample(pressed: true, enabled: false) == 0)
    }
  }

  @Test func phonePressRemainsActiveUntilEveryControlIsReleased() {
    var pressed = PhoneControlPressed.defaultValue
    PhoneControlPressed.reduce(value: &pressed) { true }
    PhoneControlPressed.reduce(value: &pressed) { false }
    #expect(pressed)
  }

  @Test @MainActor func phoneTimelineClipsShortProgressWithoutClippingTheThumb() throws {
    func track(_ seconds: CGFloat, dragging: Bool = false) throws -> NSBitmapImageRep {
      let renderer = ImageRenderer(
        content: PhoneTimelineTrack(progress: 600 * seconds / 1419, dragging: dragging)
          .frame(width: 600, height: 20))
      renderer.scale = 4
      return NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
    }
    let start = try track(0)
    let early = try track(4)
    let end = try track(1419)
    let dragging = try track(4, dragging: true)
    // At 4 seconds the fill is only 1.69 points wide, inside the left cap.
    #expect(try #require(start.colorAt(x: 3, y: 40)).alphaComponent < 0.5)
    #expect(try #require(early.colorAt(x: 3, y: 40)).alphaComponent > 0.95)
    #expect(try #require(early.colorAt(x: 3, y: 29)).alphaComponent < 0.05)
    #expect(try #require(early.colorAt(x: 8, y: 40)).alphaComponent < 0.5)
    #expect(try #require(end.colorAt(x: 2396, y: 40)).alphaComponent > 0.95)
    #expect(try #require(end.colorAt(x: 2396, y: 29)).alphaComponent < 0.05)
    #expect(try #require(dragging.colorAt(x: 6, y: 16)).alphaComponent > 0.95)
  }

  @Test @MainActor func openPlaybackMenuPreventsIdleDismissal() {
    #expect(!PlayerScreen.shouldHideControls(idle: 30, interacting: true, paused: false))
    #expect(!PlayerScreen.shouldHideControls(idle: 1, interacting: false, paused: false))
    #expect(PlayerScreen.shouldHideControls(idle: 6, interacting: false, paused: false))
  }

  @Test func phoneHeaderReservesBothSidesOfTheClockAndCentersSystemVolume() {
    for width: CGFloat in [468, 550, 696, 752] {
      let layout = PhoneHeaderLayout(width: width)
      let volumeWidth = layout.sliderWidth + 44 + (layout.showsPercent ? 56 : 0)
      #expect(layout.showsClock)
      #expect(max(140, volumeWidth) + 8 <= width / 2 - 64)
    }
    #expect(!PhoneHeaderLayout(width: 294).showsClock)
    #expect(!PhoneHeaderLayout(width: 468).showsPercent)
    #expect(PhoneHeaderLayout(width: 752).sliderWidth == 108)
    let bounds = CGRect(x: 0, y: 0, width: 108, height: 44)
    for origin: CGFloat in [0, 7, 14] {
      let track = CGRect(x: 2, y: origin, width: 104, height: 18)
      let centered = PhoneHeaderLayout.centeredTrack(track, in: bounds)
      #expect(centered.midY == bounds.midY)
      #expect(centered.minX == track.minX && centered.size == track.size)
    }
  }

  @Test @MainActor func completedPlaybackLeavesOnlyAtQueueEnd() {
    let client = PlaybackClient(address: "file:///test")
    var first = Clip()
    first.id = "first"
    first.episode = "1"
    first.playable = true
    var last = first
    last.id = "last"
    last.episode = "2"
    let rows = [first, last]
    let start = PlayerScreen(client: client, clip: first, episodes: rows, mode: "auto")
    let end = PlayerScreen(client: client, clip: last, episodes: rows, mode: "auto")
    #expect(start.completionAction(mode: "next") == .next(last))
    #expect(start.completionAction(mode: "exit") == .exit)
    #expect(end.completionAction(mode: "next") == .exit)
    #expect(end.completionAction(mode: "one") == .replay)
    #expect(end.completionAction(mode: "loop") == .next(first))
    #expect(end.completionAction(mode: "stop") == .pause)
    let movie = PlayerScreen(client: client, clip: Clip(), episodes: [], mode: "auto")
    #expect(movie.completionAction(mode: "next") == .exit)
  }

  @Test @MainActor func replacingPlaybackKeepsThePlayerWindowAndClosesEachRequestOnce() {
    let host = PlaybackPresentation()
    let main = NSWindow(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: true)
    let player = NSWindow(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: true)
    let frame = main.frame
    var closed: [Int] = []
    host.present(Text("First"), from: main) { closed.append(1) }
    host.window = player
    let first = host.request?.id
    host.present(Text("Second"), from: main) { closed.append(2) }
    #expect(host.request?.id != first)
    #expect(host.window === player)
    host.closed(main)
    #expect(closed == [1])
    #expect(host.request != nil)
    host.closed(player)
    host.closed(player)
    #expect(closed == [1, 2])
    #expect(host.request == nil && host.window == nil)
    #expect(main.frame == frame)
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
    #expect(!model.hasDiscOptions)
    #expect(screen.transportLabel(info) == "仅转音轨 · 仅将音轨转换为 AAC")
    var direct = SessionInfo()
    direct.mode = "direct"
    #expect(screen.transportLabel(direct) == "原画直放")
    direct.url = "/play/token/compatible.mp4"
    #expect(screen.transportLabel(direct) == "兼容播放")
    try await render(
      screen.desktopControls(info).background(.black).preferredColorScheme(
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
    let model = PlayerModel(client: client, downloads: nil)
    model.info = .with { $0.completionMode = "loop" }
    let screen = PlayerScreen(
      client: client, clip: first, episodes: [second, other, first],
      mode: "auto", model: model, exactVersion: true)
    #expect(screen.queue.map(\.id) == ["one", "two"])
    #expect(screen.neighbor(-1)?.id == "two")
    #expect(screen.neighbor(1)?.id == "two")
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
    #expect(!model.ended && model.native.currentItem == nil)
    model.switchingAudio = true
    try await render(screen.desktopControls(info))
    if let path = ProcessInfo.processInfo.environment["MYMEDIA_MAC_CONTROLS_PROOF"] {
      try await render(screen.playbackSurface.frame(width: 900, height: 500), snapshot: path)
    }
    try await render(screen.shortcutEditor)
    try await render(
      ZStack { screen.phoneControls }.frame(width: 844, height: 390).background(.black),
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_PHONE_CONTROLS_PROOF"])
    try await render(screen.phonePanel(info))
    second.season = "2"
    second.progress.position = 30
    try await render(
      PlaybackQueueView(client: client, rows: [first, second], current: second.id) { _ in })
    #expect(model.hasDiscOptions)
    try await render(screen.options)
    model.info = nil
    model.close()
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"] != nil))
  @MainActor func continuePastBookmarkAtDoubleSpeed() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"])

    let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
    let start = ContinuousClock.now
    let player = model.native
    player.isMuted = true
    var info = SessionInfo()
    info.duration = 15
    model.info = info
    player.replaceCurrentItem(with: AVPlayerItem(url: URL(fileURLWithPath: path)))

    func awaitPosition(_ range: Range<Double>) async throws {
      for _ in 0..<150 {
        if player.currentItem?.status == .readyToPlay, range.contains(player.currentTime().seconds)
        {
          return
        }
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
    #expect(model.actualSpeed == 2)
    try await awaitPosition(6..<8)
    model.tick(now: start.advanced(by: .seconds(1)))
    #expect(model.current >= 6)
    mark.start = 10
    mark.end = 0
    model.seekToPoint(mark)
    try await awaitPosition(10..<12)

  }
#endif

@Test @MainActor func manualRateIsLocalToWorkAndBoostDoesNotOverwriteIt() throws {
  let suite = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: suite))
  defer { storage.removePersistentDomain(forName: suite) }
  storage.set(1.25, forKey: "defaultRate")
  var clip = Clip()
  clip.series = "星河"
  clip.libraryID = "one"
  clip.id = "episode1"
  let model = PlayerModel(client: PlaybackClient(address: "http://127.0.0.1:1"), downloads: nil)
  model.trackPreferences = TrackPreferences(clip, server: "local", defaults: storage)
  var controls = SessionControls()
  controls.chooseRate(1.75, for: model)
  model.setRate(2, boost: true)
  clip.id = "episode2"
  #expect(TrackPreferences(clip, server: "local", defaults: storage).rate == 1.75)
  #expect(TrackPreferences(clip, server: "other", defaults: storage).rate == 1.25)
  clip.libraryID = "two"
  model.trackPreferences = TrackPreferences(clip, server: "local", defaults: storage)
  controls.apply(to: model)
  #expect(model.trackPreferences?.rate == 1.25)
  #expect(model.speed == 1.75)
}

@Test @MainActor func liveActivityStopsOnlyForItsOwnPlayerAndIgnoresReviews() {
  let actions = PhoneActions()
  let client = PlaybackClient(address: "file:///offline")
  let model = PlayerModel(client: client, downloads: nil)
  var clip = Clip()
  clip.title = "第 3 集"
  var info = SessionInfo()
  info.duration = 100
  model.info = info
  model.ready = true
  model.current = 25
  var changes = [PhoneActions.Status?]()
  actions.publish = { download, state in
    #expect(!download)
    changes.append(state)
  }
  model.reviewAt = 0
  actions.playback(model, clip: clip)
  #expect(changes.isEmpty)
  model.reviewAt = nil
  actions.playback(model, clip: clip)
  #expect(changes.count == 1)
  #expect(changes.first??.progress == 0.25)
  actions.stop(PlayerModel(client: client, downloads: nil))
  #expect(changes.count == 1)
  model.ready = false
  actions.togglePlayback()
  #expect(!model.paused)
  actions.stop(model)
  #expect(changes.count == 2 && changes[1] == nil)
  actions.open(.search("星空"))
  #expect(actions.destination?.id == "search:星空")
  #expect(PhoneActions.Status("a", detail: "", position: 60, total: 12).progress == 1)
  #expect(PhoneActions.Status("a", detail: "", position: .nan, total: 0).progress == 0)
  model.info = nil
  model.close()
}

@Test func mediaSummaryBoundsLocalPromptAndIncludesOnlySelectedText() {
  #expect(MediaIntelligence.excerpt("  简介  ", keyword: "") == "简介")
  #expect(MediaIntelligence.excerpt("导演 Alice", keyword: "alice") == "导演 Alice")
  #expect(MediaIntelligence.excerpt("片名", keyword: "地点").contains("没有找到"))
  let prompt = MediaIntelligence.prompt(
    title: "名称", synopsis: String(repeating: "故", count: 2000) + "尾部", question: "  ")
  #expect(!prompt.contains("尾部"))
  #expect(prompt.contains("避免透露结局"))
  #expect(
    MediaIntelligence.prompt(title: "名称", synopsis: "地点", question: "  发生在哪？ ").contains("发生在哪？"))
}

@Test @MainActor func phoneResumeUsesOnlyTheFullScreenPresentation() {
  let actions = PhoneActions()
  let cover = actions.presentation(playback: true)
  let sheet = actions.presentation(playback: false)
  actions.open(.resume)
  #expect(cover.wrappedValue == .resume && sheet.wrappedValue == nil)
  actions.open(.downloads)
  cover.wrappedValue = nil
  #expect(cover.wrappedValue == nil && sheet.wrappedValue == .downloads)
  actions.open(.resume)
  sheet.wrappedValue = nil
  #expect(cover.wrappedValue == .resume)
  cover.wrappedValue = nil
  #expect(actions.destination == nil)
}
