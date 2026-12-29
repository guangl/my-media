import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AVFoundation
#endif

private func skipReport() throws -> EpisodeSkips {
  let json = """
    {"duration":120,"revision":3,"segments":[
      {"kind":"recap","start":0,"end":10,"action":"manual"},
      {"kind":"op","start":10,"end":30,"action":"auto"},
      {"kind":"ed","start":80,"end":100,"action":"auto"},
      {"kind":"preview","start":110,"end":120,"action":"off"}
    ]}
    """
  return try JSONDecoder().decode(EpisodeSkips.self, from: Data(json.utf8))
}

@Test func skipOnlyMarkedRangeAndPreservePostCredits() throws {
  var state = SkipState()
  state.plan = try skipReport()
  #expect(state.plan?.active(at: 0)?.title == "跳过前情回顾")
  #expect(state.automaticTarget(at: 1) == nil)
  #expect(state.automaticTarget(at: 10) == 30)
  #expect(state.automaticTarget(at: 11) == nil)
  #expect(state.plan?.active(at: 30) == nil)
  #expect(state.automaticTarget(at: 82) == 100)
  #expect(state.plan?.active(at: 100) == nil)
  #expect(state.plan?.active(at: 115) == nil)
}

@Test func userSeekBeforeMarkersLoadSuppressesAutomaticSkip() throws {
  var state = SkipState()
  state.userSeek(12)
  state.plan = try skipReport()
  #expect(state.automaticTarget(at: 12.1) == nil)
  #expect(state.plan?.active(at: 13)?.title == "跳过片头")
  #expect(state.automaticTarget(at: 81) == 100)
}

@Test func rejectMismatchedOrInvalidSkipRanges() throws {
  var clip = Clip()
  clip.revision = "3"
  let report = try skipReport()
  #expect(report.matches(clip, duration: 120))
  #expect(!report.matches(clip, duration: 118))
  clip.revision = "4"
  #expect(!report.matches(clip, duration: 120))
  let invalid = EpisodeSkips(
    revision: 3, duration: 120,
    segments: [
      .init(kind: "op", start: 0, end: 120, action: "auto"),
      .init(kind: "ed", start: 100, end: 121, action: "auto"),
      .init(kind: "other", start: 0, end: 10, action: "auto"),
    ])
  #expect(invalid.skippable.isEmpty)
  #expect(invalid.active(at: 1) == nil)
  #expect(invalid.active(at: 105) == nil)
}

@Test @MainActor func episodeSkipWaitsForReadyPlayer() throws {
  let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
  model.skips.plan = try skipReport()
  model.current = 11
  #expect(model.playbackTarget(ready: false, done: false) == nil)
  #expect(model.playbackTarget(ready: true, done: false) == 30)
  #expect(model.playbackTarget(ready: true, done: false) == nil)
  #expect(model.skipMarker?.title == "跳过片头")
}

@Test @MainActor func downloadSkipsSurviveReopeningAndUnavailablePolicy() async throws {
  let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let server = "http://127.0.0.1:1"
  var clip = Clip()
  clip.id = UUID().uuidString
  clip.revision = "3"
  clip.series = "测试剧集"
  clip.path = "S01E02.mp4"
  var info = SessionInfo()
  info.session = UUID().uuidString
  info.duration = 120
  do {
    let store = try DownloadStore(directory: directory)
    let row = try store.entry(server, clip: clip)
    let url = try #require(URL(string: server))
    try await store.companions(row, info: info, url: url)
    #expect(row.skipSnapshot == nil && row.info?.session == info.session)
    row.saveSkips(try skipReport())
    try await store.companions(row, info: info, url: url)
  }
  let store = try DownloadStore(directory: directory)
  let row = try #require(try store.lookup(server, item: clip.id))
  #expect(row.offlineSkips(duration: 120)?.active(at: 12)?.action == "auto")
  #expect(row.offlineSkips(duration: 120)?.active(at: 2)?.action == "manual")
  #expect(row.offlineSkips(duration: 121) == nil)
  row.skipSnapshot = Data([255])
  #expect(row.offlineSkips(duration: 120) == nil)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_THEME_EPISODE"] != nil))
  @MainActor func seekDetectedThemesOnNativePlayer() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_THEME_SERVER"]))
    var clip = Clip()
    clip.id = try #require(env["MYMEDIA_THEME_EPISODE"])
    clip.episode = "2"
    let info = try await client.start(clip.id, engine: "apple")
    defer { Task { await client.close(info.session) } }
    let plan = try await client.episodeSkips(clip, duration: info.duration)
    let model = PlayerModel(client: client, downloads: nil)
    model.skips.plan = plan
    let player = AVPlayer(url: try client.mediaURL(info))
    defer { player.replaceCurrentItem(with: nil) }
    for _ in 0..<200 {
      if player.status != .unknown { break }
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(player.status == .readyToPlay)
    for kind in ["op", "ed"] {
      let mark = try #require(plan?.segments.first { $0.kind == kind })
      model.current = mark.start + 0.5
      let target = try #require(model.playbackTarget(ready: true, done: false))
      let landed = await player.seek(
        to: CMTime(seconds: target, preferredTimescale: 600),
        toleranceBefore: .zero, toleranceAfter: .zero)
      #expect(landed && abs(player.currentTime().seconds - mark.end) < 0.1)
      let generation = model.pendingSeek.begin(target, skipOrigin: model.current)
      model.pendingSeek.complete(generation, succeeded: landed)
      #expect(model.acceptSeek(at: player.currentTime().seconds))
      #expect(model.canUndoSkip)
    }
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_SKIP_ITEMS"] != nil))
  @MainActor func chapterPolicyFromServerControlsMacPlayback() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let items = try #require(env["MYMEDIA_SKIP_ITEMS"]).split(separator: ",")
    try #require(items.count == 2)
    for (index, item) in items.enumerated() {
      var clip = Clip()
      clip.id = String(item)
      clip.episode = String(index + 1)
      let info = try await client.start(clip.id, engine: "apple")
      let report = try await client.episodeSkips(clip, duration: info.duration)
      let plan = try #require(report)
      let actions =
        env["MYMEDIA_SKIP_POLICY"] == "manual"
        ? ["manual", "off", "manual", "manual"]
        : ["manual", index == 0 ? "off" : "auto", index == 0 ? "off" : "auto", "manual"]
      #expect(plan.segments.map(\.action) == actions)
      try await exerciseChapters(client, info, plan)
      await client.close(info.session)
    }
  }

  @MainActor private func exerciseChapters(
    _ client: PlaybackClient, _ info: SessionInfo, _ plan: EpisodeSkips
  ) async throws {

    let model = PlayerModel(client: client, downloads: nil)
    model.info = info
    let player = model.native
    model.skips.plan = plan
    player.isMuted = true
    player.replaceCurrentItem(with: AVPlayerItem(url: try client.mediaURL(info)))
    try await waitForFrame(player, at: 0)
    for marker in plan.segments {
      let position = marker.start + 0.5
      // Advance the playback clock without recording a user scrub into the marker.
      model.seek(position, fromMarker: true)
      try await waitForFrame(player, at: position)
      model.current = player.currentTime().seconds
      let automatic = model.playbackTarget(ready: true, done: false)
      if marker.action == "off" {
        #expect(model.skipMarker == nil && automatic == nil)
        continue
      }
      if marker.action == "manual" {
        #expect(automatic == nil)
        let button = try #require(model.skipMarker)
        #expect(button.title == marker.title && button.kind == marker.kind)
        // The preview ends at EOF. Leave the player paused on its prompt.
        if marker.kind == "preview" { continue }
        model.skipCurrentMarker()
      } else {
        #expect(automatic == marker.end)
        model.seek(try #require(automatic), fromMarker: true)
      }
      try await waitForFrame(player, at: marker.end)
      if marker.kind == "ed" {
        model.current = player.currentTime().seconds
        #expect(model.skipMarker == nil && model.current < 10)
      }
    }
  }

  @MainActor private func waitForFrame(_ player: AVPlayer, at seconds: Double) async throws {
    for _ in 0..<250 {
      if player.currentItem?.status == .readyToPlay,
        abs(player.currentTime().seconds - seconds) < 0.05
      {
        return
      }
      try await Task.sleep(for: .milliseconds(20))
    }
    throw URLError(.timedOut)
  }
#endif

@Test @MainActor func manualRecapDoesNotSuppressAdjacentAutomaticOpening() throws {
  let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  var info = SessionInfo()
  info.duration = 120
  model.info = info
  model.skips.plan = try skipReport()
  model.current = 5
  model.skipCurrentMarker()
  #expect(model.current == 10)
  #expect(model.playbackTarget(ready: true, done: false) == 30)
  model.current = 55
  model.skipCurrentMarker()
  #expect(model.current == 55)
}

@Test @MainActor func serverRulesIgnoreLegacyOverridesAndUndoDoesNotSkipTwice() throws {
  let suite = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: suite))
  defer { storage.removePersistentDomain(forName: suite) }
  var clip = Clip()
  clip.libraryID = "library"
  clip.series = "星河"
  let preferences = TrackPreferences(clip, server: "local", defaults: storage)
  let scope = try #require(preferences.scope)
  storage.set(1.25, forKey: "defaultRate")
  #expect(preferences.rate == 1.25)
  storage.set(1.5, forKey: "rate." + scope)
  #expect(preferences.rate == 1.25)
  #expect(TrackPreferences(clip, server: "other", defaults: storage).rate == 1.25)
  storage.set(0, forKey: "rate." + scope)
  #expect(preferences.rate == 1.25)
  storage.set("不跳过", forKey: "skip.ed")
  let model = PlayerModel(client: PlaybackClient(address: "file:///offline"), downloads: nil)
  model.skips.plan = EpisodeSkips(
    revision: 3, duration: 120,
    segments: [.init(kind: "op", start: 10, end: 30, action: "manual")])
  #expect(model.skips.automaticTarget(at: 11) == nil)
  #expect(model.skips.active(at: 11)?.title == "跳过片头")
  model.skips.plan = try skipReport()
  var info = SessionInfo()
  info.duration = 120
  model.info = info
  model.current = 11
  #expect(model.playbackTarget(ready: true, done: false) == 30)
  #expect(!model.canUndoSkip)
  let failed = model.pendingSeek.begin(30, skipOrigin: model.current)
  model.pendingSeek.complete(failed, succeeded: false)
  #expect(!model.acceptSeek(at: 30) && !model.canUndoSkip)
  let generation = model.pendingSeek.begin(30, skipOrigin: model.current)
  model.pendingSeek.complete(generation, succeeded: true)
  #expect(!model.acceptSeek(at: 11) && !model.canUndoSkip)
  #expect(model.acceptSeek(at: 30) && model.canUndoSkip)
  model.current = 30
  model.undoSkip()
  #expect(!model.canUndoSkip && model.current == 11)
  #expect(model.playbackTarget(ready: true, done: false) == nil)
  #expect(model.skips.automaticTarget(at: 81) == 100)
}

@Test func openingAndEndingUseServerActions() throws {
  let plan = try skipReport()
  #expect(plan.active(at: 11)?.action == "auto")
  #expect(plan.active(at: 85)?.action == "auto")
  #expect(plan.active(at: 5)?.action == "manual")
}

@Test @MainActor func overlappingManualMarkersDoNotOfferUndoForNormalProgress() {
  let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  var info = SessionInfo()
  info.duration = 1420
  model.info = info
  model.skips.plan = EpisodeSkips(
    revision: 6, duration: 1420,
    segments: [
      .init(kind: "op", start: 1219, end: 1240, action: "manual"),
      .init(kind: "ed", start: 1239.793, end: 1332.75, action: "manual"),
    ])
  model.current = 1239.9
  model.skipCurrentMarker()
  #expect(!model.canUndoSkip)
  let generation = model.pendingSeek.begin(1240, skipOrigin: 1239.9)
  model.pendingSeek.complete(generation, succeeded: true)
  #expect(model.acceptSeek(at: 1240.1))
  model.current = 1247
  #expect(model.playbackTarget(ready: true, done: false) == nil)
  #expect(!model.canUndoSkip && model.skipMarker?.title == "跳过片尾")
}

@Test func skipPreferencesApplyOnlyToTheirOwnSeriesAndAllowFirstOpening() throws {
  let name = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: name))
  defer { defaults.removePersistentDomain(forName: name) }
  var state = SkipState()
  state.scope = "show"
  let marker = try skipReport().segments[1]
  defaults.set("afterFirst", forKey: "skip.op.show")
  #expect(!state.shouldSkip(marker, defaults: defaults))
  state.firstInSession = false
  #expect(state.shouldSkip(marker, defaults: defaults))
  defaults.set("manual", forKey: "skip.op.show")
  #expect(!state.shouldSkip(marker, defaults: defaults))
  state.scope = "other"
  #expect(state.shouldSkip(marker, defaults: defaults))
}

@Test func unmarkedEndingRequiresManualActionAndStopsAtNextChapter() throws {
  var state = SkipState()
  #expect(state.manualEnding(at: 1200, duration: 1440, chapters: []) == nil)
  #expect(state.manualEnding(at: 1320, duration: 1440, chapters: [1410, 1380]) == 1380)
  #expect(state.manualEnding(at: 1320, duration: 1440, chapters: []) == 1440)
  #expect(state.automaticTarget(at: 1320) == nil)
  state.plan = EpisodeSkips(
    revision: 1, duration: 1440,
    segments: [
      .init(kind: "ed", start: 1300, end: 1390, action: "off")
    ])
  #expect(state.manualEnding(at: 1320, duration: 1440, chapters: []) == nil)
  #expect(state.manualEnding(at: 1410, duration: 1440, chapters: []) == nil)
}

@Test func unmarkedOpeningUsesOneManualJumpAndHonorsKnownMarkers() throws {
  var state = SkipState()
  #expect(state.manualOpening(at: 10, duration: 1440, chapters: []) == 90)
  #expect(state.manualOpening(at: 52.7, duration: 1440, chapters: []) == 90)
  #expect(state.manualOpening(at: 90, duration: 1440, chapters: []) == nil)
  #expect(state.manualOpening(at: 81, duration: 1440, chapters: [0, 80, 120]) == nil)
  #expect(state.manualOpening(at: 10, duration: 1440, chapters: [0, 80, 120]) == 80)
  #expect(state.manualOpening(at: 220, duration: 1440, chapters: []) == nil)
  #expect(state.automaticTarget(at: 10) == nil)
  state.markOpeningSkipped()
  #expect(state.manualOpening(at: 100, duration: 1440, chapters: []) == nil)
  var marked = SkipState()
  marked.plan = try skipReport()
  #expect(marked.manualOpening(at: 0, duration: 1440, chapters: []) == nil)
}

@Test func timelineAndSkipButtonsAgreeAfterTheOpening() {
  var state = SkipState()
  state.plan = EpisodeSkips(
    revision: 1, duration: 1419,
    segments: [
      .init(kind: "ed", start: 1234, end: 1316, action: "manual"),
      .init(kind: "preview", start: 1380, end: 1419, action: "off"),
    ])
  #expect(state.plan?.skippable.map(\.kind) == ["ed"])
  #expect(state.active(at: 105.1) == nil)
  #expect(state.manualOpening(at: 105.1, duration: 1419, chapters: [0, 1234, 1316]) == nil)
  #expect(state.active(at: 1234)?.end == 1316)
  #expect(state.active(at: 1316) == nil)
  #expect(state.manualEnding(at: 1316, duration: 1419, chapters: []) == nil)
  #expect(state.active(at: 1390) == nil)
}

@Test func fallbackDoesNotCrossProtectedSegments() {
  var state = SkipState()
  state.plan = EpisodeSkips(
    revision: 1, duration: 1440,
    segments: [
      .init(kind: "recap", start: 15, end: 45, action: "off"),
      .init(kind: "preview", start: 1400, end: 1440, action: "manual"),
    ])
  #expect(state.manualOpening(at: 1, duration: 1440, chapters: []) == nil)
  #expect(state.manualEnding(at: 1320, duration: 1440, chapters: []) == nil)
  #expect(state.manualEnding(at: 1320, duration: 1440, chapters: [1390]) == 1390)
}
