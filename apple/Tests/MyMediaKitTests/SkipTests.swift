import Foundation
import Testing

@testable import MyMediaKit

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
  #expect(invalid.active(at: 1) == nil)
  #expect(invalid.active(at: 105) == nil)
}

@Test @MainActor func segmentLoopTakesPriorityOverEpisodeSkip() throws {
  let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
  model.skips.plan = try skipReport()
  model.current = 11
  #expect(model.playbackTarget(ready: false, done: false) == nil)
  model.loop.begin(10)
  #expect(model.skipMarker == nil)
  #expect(model.playbackTarget(ready: true, done: false) == nil)
  model.loop.finish(12)
  model.current = 12
  #expect(model.playbackTarget(ready: true, done: false) == 10)
  model.loop = SegmentLoop()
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
