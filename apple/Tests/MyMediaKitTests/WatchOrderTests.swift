import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

@Test func libraryStatusUsesTheWholeSeriesAndIndividualMovieProgress() {
  var clip = Clip()
  #expect(LibraryViewingStatus.status(for: clip, summary: nil) == .unwatched)
  clip.progress.position = 42
  #expect(LibraryViewingStatus.status(for: clip, summary: nil) == .watching)
  clip.progress.watched = true
  #expect(LibraryViewingStatus.status(for: clip, summary: nil) == .finished)
  clip.series = "星河"
  clip.episode = "1"
  #expect(LibraryViewingStatus.status(for: clip, summary: nil) == nil)
  func summary(_ watched: Int, started: Bool = false) -> WorkSummary {
    WorkSummary(
      seasons: 1, episodes: 2, specials: 1, watched: watched, missing: 0,
      upcoming: nil, fresh: false, versions: 2, inProgress: started)
  }
  #expect(LibraryViewingStatus.status(for: clip, summary: summary(1)) == .watching)
  #expect(summary(0).viewingStatus == .unwatched)
  #expect(summary(0, started: true).viewingStatus == .watching)
  #expect(summary(2).viewingStatus == .watching)
  #expect(summary(3).viewingStatus == .finished)
  #expect(LibraryViewingStatus.watching.badge(summary: summary(1)) == "2 集未看")
  #expect(LibraryViewingStatus.finished.badge(summary: summary(3)) == "已看完")
  #expect(LibraryViewingStatus.unwatched.badge(summary: nil) == "未看")
}

@Test func separatesTimelineFromAirDatesAndSpecials() throws {
  func candidate(
    _ title: String, _ season: String, _ date: String?, _ code: String,
    _ ranks: (air: Int, story: Int)
  ) -> WatchCandidate {
    WatchCandidate(
      id: title, season: season, episode: "1", title: title, air: date, label: "",
      primaryWork: true, filename: title,
      plan: .init(
        relation: code, special: code == "ova", airRank: ranks.air, storyRank: ranks.story))
  }
  let regular = candidate("星河", "1", "2023-01-01", "main", (1, 1))
  let prequel = candidate("星河 前传", "1", "2024-01-01", "prequel", (2, 0))
  let extra = candidate("星河 OVA", "0", nil, "ova", (4, 2))
  let recap = candidate("星河 总集篇", "2", "2022-01-01", "recap", (0, 3))
  let sequel = candidate("星河 续作", "1", "2026-01-01", "sequel", (3, 4))
  let entries = [regular, prequel, extra, recap, sequel]
  let aired = entries.sorted { WatchCandidate.precedes($0, $1, byAir: true) }
  let story = entries.sorted { WatchCandidate.precedes($0, $1, byAir: false) }
  #expect(aired == [recap, regular, prequel, sequel, extra])
  #expect(story.first == prequel && story.last == sequel)
  #expect(entries.filter(\.special) == [extra])
  #expect(recap.relation == "总集篇")
  #expect(regular.display == "星河 · S1 E1")
  let report = WorkSummary(
    seasons: 2, episodes: 18, specials: 2, watched: 3, missing: 1,
    upcoming: nil, fresh: true, versions: 2)
  #expect(report.posterCaption == "2 季 · 18 集 · 2 特别篇 · 2 版本 · 缺 1 集")
  #expect(report.caption == "2 季 · 18 集 · 2 特别篇 · 3 已看 · 17 未看 · 2 版本 · 缺 1 集 · 新集")
}

@Test func versionsMatchDeviceAndValidateLibraryPath() throws {
  let address = "http://127.0.0.1:8787/media"
  let lib = UUID().uuidString
  let url = try Versions.url(address, library: lib, item: "abc", rate: 50)
  #expect(url.path == "/media/manage/versions/" + lib)
  #expect(url.query?.contains("maxMbps=50") == true)
  #expect(url.query?.contains("device=" + Versions.device) == true)
  #expect(throws: URLError.self) { try Versions.url(address, library: "../", item: "abc", rate: 0) }
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_WATCH_BASE"] != nil))
  @MainActor func watchOrderAndThemesAgainstIsolatedNASFixture() async throws {
    let env = ProcessInfo.processInfo.environment
    let base = try #require(env["MYMEDIA_WATCH_BASE"])
    let id = try #require(env["MYMEDIA_WATCH_ID"])
    let client = PlaybackClient(address: base)
    let clip = try #require(try await client.clips([id]).first)
    let candidates = try await WatchOrderClient.fetch(client.address, item: id)
    #expect(Set(candidates.map(\.relation)) == Set(["正篇", "OVA", "剧场版"]))
    let report = try await WorkSummary.read(client, library: clip.libraryID, ids: [id])
    #expect(report[id]?.missing == 1 && report[id]?.versions == 2)
    let user = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: user))
    defer { storage.removePersistentDomain(forName: user) }
    let store = ThemeStore(base, storage: storage)
    var custom = AppearanceSettings()
    custom.tint = [0.5, 0.6, 0.8]
    custom.spacing = 20
    store.save(custom, enabled: true)
    await store.sync()
    #expect(store.status.contains("版本 1"))
    let phone = ThemeStore(base + "/", storage: storage)
    phone.save(AppearanceSettings(), enabled: true)
    await phone.sync()
    #expect(phone.remote?.settings == custom)
    phone.resolve(useLocal: false)
    #expect(phone.settings == custom)
    try await render(WatchOrder(client: client, clip: clip))
    try await render(ClipDetail(client: client, library: clip.libraryID, clip: clip))
  }
#endif

@Test func additionalWatchOrderRelationsAndResources() throws {
  for (code, relation) in [
    ("oad", "OAD"), ("movie", "剧场版"), ("side_story", "外传"),
    ("special", "特别篇"), ("related", "关联作品"),
  ] {
    let item = WatchCandidate(
      id: code, season: "1", episode: "1", title: "作品", air: nil, label: "",
      primaryWork: false, filename: code,
      plan: .init(relation: code, special: false, airRank: 0, storyRank: 0))
    #expect(item.relation == relation)
  }
  let file = Versions.File(
    id: "a", revision: "1", path: "a.mp4", technical: "HEVC",
    bytes: 1_000_000, mbps: 10.2, playable: true)
  #expect(file.summary.hasPrefix("HEVC · ") && file.summary.hasSuffix("10.2 Mbps"))
  let episode = Versions.File(
    id: "b", revision: "1", path: "b.mkv", technical: "1421.0 秒 · 1080p",
    bytes: nil, mbps: 8.3, playable: true, info: .init(resolution: "1080p", video: "h264"))
  #expect(episode.summary == "1080P · H264 · 8.3 Mbps")
  #expect(MediaProperties.parts("1421.0 秒", path: "a.mp4").isEmpty)
}

#if os(macOS)
  @Test @MainActor func disconnectedDetailPanels() async throws {
    let client = PlaybackClient(address: "file:///unreachable-" + UUID().uuidString)
    var clip = Clip()
    clip.id = UUID().uuidString
    clip.libraryID = UUID().uuidString
    clip.title = "外部片源"
    clip.provider = "bangumi"
    clip.externalID = "123"
    clip.chineseSubtitles = "unknown"
    try await render(WatchOrder(client: client, clip: clip))
    try await render(
      VersionSelector(client: client, library: clip.libraryID, clip: clip, selected: .constant(nil))
    )
    try await render(WorkResources(client: client, clip: clip))
    do {
      _ = try await WorkSummary.read(client, library: clip.libraryID, ids: [])
      Issue.record("空页不应发送请求")
    } catch URLError.badURL {}
  }
#endif

@Test @MainActor func watchOrderEditsPreserveIdentityAndPlaybackOrder() {
  let names = ["正篇", "特别篇", "总集篇", "前传", "剧场版"]
  let candidates = names.enumerated().map { index, name in
    WatchCandidate(
      id: String(index), season: "1", episode: String(index + 1), title: name,
      air: "2026-01-0\(index + 1)", label: "", primaryWork: true, filename: name,
      plan: .init(
        relation: ["main", "special", "recap", "prequel", "movie"][index], special: index == 1,
        airRank: index, storyRank: [1, 2, 3, 0, 4][index]))
  }
  #expect(candidates[0].rowTitle == "S1 E1")
  var selection = WatchSelection(rows: candidates)
  selection.skipSpecials = true
  selection.toggleAll()
  #expect(selection.playlist.items.isEmpty)
  selection.toggleAll()
  #expect(selection.playlist.items == ["0", "2", "3", "4"])
  selection.skipSpecials = false
  selection.shift("0", by: -1)
  #expect(selection.ordering == .air)
  selection.shift("0", by: 1)
  #expect(selection.ordering == nil && selection.playlist.items.prefix(2) == ["1", "0"])
  selection.title = "连续播放"
  selection.sortRows(by: .story)
  #expect(selection.playlist.items.first == "3")
  selection.move(IndexSet(integer: 0), to: 2)
  #expect(selection.ordering == nil && selection.playlist.items[1] == "3")
  selection.sortRows(by: .air)
  #expect(selection.playlist.items == ["0", "1", "2", "3", "4"])
  selection.move(IndexSet(integer: 4), to: 1)
  #expect(selection.ordering == nil)
  #expect(selection.playlist.items == ["0", "4", "1", "2", "3"])
  selection.skipRecaps = true
  selection.skipSpecials = true
  selection.toggle("3")
  #expect(selection.playlist.items == ["0", "4"])
  selection.toggle("3")
  let list = selection.playlist
  #expect(list.valid && list.items == ["0", "4", "3"])
  let clips = list.items.map { id in
    Clip.with {
      $0.id = id
      $0.playable = true
    }
  }
  let screen = PlayerScreen(
    client: PlaybackClient(address: "file:///isolated"), clip: clips[0],
    episodes: clips, mode: "auto", playlistID: list.id)
  #expect(screen.queue.map(\.id) == list.items)
  #expect(selection.rows.map(\.episode) == ["1", "5", "2", "3", "4"])
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_APPLE_COVERAGE"] != nil))
  @MainActor func versionPreferenceAgainstPlaybackFixture() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let id = try #require(env["MYMEDIA_ITEM"])
    let client = PlaybackClient(address: address)
    let clip = try #require(try await client.clips([id]).first)
    let library = clip.libraryID
    let speed = await NetworkSample.shared.limit(address)
    #expect((speed ?? 0) > 0)
    #expect(await NetworkSample.shared.limit(address) == speed)
    let report = try await Versions.read(address, library: library, item: id, rate: -1)
    let file = try #require(report.versions.first { $0.id == id })
    try await Versions.prefer(file, at: address, library: library, rate: 0, clear: false)
    let updated = try await Versions.read(address, library: library, item: id, rate: 0)
    #expect(updated.preferred == file.id && updated.recommended == file.id)
    try await Versions.prefer(file, at: address, library: library, rate: 0, clear: true)
    let reset = try await Versions.read(address, library: library, item: id, rate: 0)
    #expect(reset.preferred == nil)
    let stale = Versions.File(
      id: id, revision: "-1", path: clip.path, technical: "",
      bytes: nil, mbps: nil, playable: true)
    do {
      try await Versions.prefer(stale, at: address, library: library, rate: 0, clear: false)
      Issue.record("过期条目不应被设为首选")
    } catch URLError.badServerResponse {}
  }
#endif

@Test func networkSampleReservesHeadroom() async {
  #expect(NetworkSample.budget(seconds: 0.1) == 62)
  #expect(NetworkSample.budget(seconds: 0.000001) == 1000)
  #expect(NetworkSample.budget(seconds: 0) == nil)
  #expect(NetworkSample.budget(seconds: .nan) == nil)
  #expect(await NetworkSample.shared.limit("file:///offline") == nil)
}

@Test func filteredBatchSelectionPreservesOmittedSpecialsAcrossSorting() {
  func episode(_ id: String, _ season: String) -> WatchCandidate {
    WatchCandidate(
      id: id, season: season, episode: "1", title: id, air: nil, label: "",
      primaryWork: true, filename: id,
      plan: .init(
        relation: season == "0" ? "ova" : "main", special: season == "0", airRank: 0,
        storyRank: season == "0" ? 1 : 0))
  }
  let special = episode("OVA", "0")
  let main = episode("正篇", "1")
  var selection = WatchSelection(rows: [special, main])
  selection.toggle(special.id)
  selection.skipSpecials = true
  selection.toggleAll()
  #expect(!selection.includes(main))
  selection.sortRows(by: .story)
  selection.toggleAll()
  selection.skipSpecials = false
  #expect(selection.includes(main))
  #expect(!selection.includes(special))
}

@Test func legacyWatchCandidatesRemainManuallyEditable() throws {
  let data = Data(
    #"""
    [{"id":"b","title":"OVA","season":"1","episode":"1","label":"","primaryWork":true,"filename":"b"},
     {"id":"a","title":"前传","season":"1","episode":"2","label":"","primaryWork":true,"filename":"a"}]
    """#
    .utf8)
  var selection = WatchSelection(rows: try JSONDecoder().decode([WatchCandidate].self, from: data))
  selection.sortRows(by: .story)
  #expect(selection.ordering == nil && selection.playlist.items == ["b", "a"])
  selection.shift("a", by: -1)
  #expect(selection.playlist.items == ["a", "b"])
}
