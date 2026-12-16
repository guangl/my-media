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
    WorkSummary(seasons: 1, episodes: 2, specials: 1, watched: watched, missing: 0,
                upcoming: nil, fresh: false, versions: 2, inProgress: started)
  }
  #expect(LibraryViewingStatus.status(for: clip, summary: summary(1)) == .watching)
  #expect(summary(0).viewingStatus == .unwatched)
  #expect(summary(0, started: true).viewingStatus == .watching)
  #expect(summary(2).viewingStatus == .watching)
  #expect(summary(3).viewingStatus == .finished)
}

@Test func separatesTimelineFromAirDatesAndSpecials() throws {
  func candidate(_ title: String, _ season: String, _ date: String?) -> WatchCandidate {
    WatchCandidate(
      id: title, season: season, episode: "1", title: title, air: date, label: "",
      kind: "anime", primaryWork: true, filename: title)
  }
  let regular = candidate("星河", "1", "2023-01-01")
  let prequel = candidate("星河 前传", "1", "2024-01-01")
  let extra = candidate("星河 OVA", "0", nil)
  let recap = candidate("星河 总集篇", "2", "2022-01-01")
  let sequel = candidate("星河 续作", "1", "2026-01-01")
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

@Test func versionsMatchDeviceAndUseOnlyKnownSourceLinks() throws {
  let address = "http://127.0.0.1:8787/media"
  let lib = UUID().uuidString
  let url = try Versions.url(address, library: lib, item: "abc", rate: 50)
  #expect(url.path == "/media/manage/versions/" + lib)
  #expect(url.query?.contains("maxMbps=50") == true)
  #expect(url.query?.contains("device=" + Versions.device) == true)
  #expect(throws: URLError.self) { try Versions.url(address, library: "../", item: "abc", rate: 0) }
  var item = Clip()
  item.externalID = "777"
  item.provider = "tmdb"
  #expect(item.providerLink?.path == "/movie/777")
  item.series = "星河"
  #expect(item.providerLink?.path == "/tv/777")
  item.provider = "unknown"
  #expect(item.providerLink == nil)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_WATCH_BASE"] != nil))
  @MainActor func watchOrderAndThemesAgainstIsolatedNASFixture() async throws {
    let env = ProcessInfo.processInfo.environment
    let base = try #require(env["MYMEDIA_WATCH_BASE"])
    let id = try #require(env["MYMEDIA_WATCH_ID"])
    let client = PlaybackClient(address: base)
    let clip = try #require(try await client.clips([id]).first)
    let candidates = try await WatchCandidate.fetch(client, item: id)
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
  for (name, relation) in [
    ("星空 OAD", "OAD"), ("星空 剧场版", "剧场版"), ("星空 外传", "外传"),
    ("星空 特别篇", "特别篇"), ("星空", "关联作品"),
  ] {
    let item = WatchCandidate(
      id: name, season: "1", episode: "1", title: name, air: nil, label: "",
      kind: "anime", primaryWork: false, filename: name)
    #expect(item.relation == relation)
  }
  var clip = Clip()
  #expect(clip.providerLink == nil)
  clip.externalID = "123"
  for (source, host) in [
    ("tvmaze", "www.tvmaze.com"), ("imdb", "www.imdb.com"), ("bangumi", "bgm.tv"),
    ("wikidata", "www.wikidata.org"),
  ] {
    clip.provider = source
    #expect(clip.providerLink?.host == host)
  }
  let file = Versions.File(
    id: "a", revision: "1", path: "a.mp4", technical: "HEVC",
    bytes: 1_000_000, mbps: 10.2, playable: true)
  #expect(file.summary.hasPrefix("HEVC · ") && file.summary.hasSuffix("10.2 Mbps"))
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
      air: "2026-01-0\(index + 1)", label: "", kind: "anime", primaryWork: true, filename: name)
  }
  var selection = WatchSelection(rows: candidates)
  selection.title = "连续播放"
  selection.ordering = "剧情顺序"
  selection.sortRows()
  #expect(selection.playlist.items.first == "3")
  selection.ordering = "播出时间"
  selection.sortRows()
  #expect(selection.playlist.items == ["0", "1", "2", "3", "4"])
  selection.move(IndexSet(integer: 4), to: 1)
  selection.sortRows()
  #expect(selection.ordering == "自定义")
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

@Test func episodeStripKeepsSelectedVersionAndDistinguishesUnnumberedItems() {
  var unavailable = Clip()
  unavailable.id = "old"
  unavailable.season = "1"
  unavailable.episode = "3"
  var available = unavailable
  available.id = "available"
  available.playable = true
  var selected = available
  selected.id = "selected"
  var bonus = available
  bonus.id = "bonus"
  bonus.episode = ""
  var trailer = bonus
  trailer.id = "trailer"
  let group = EpisodeSection(id: "1", items: [unavailable, available, selected, bonus, trailer])
  #expect(group.title == "第 1 季")
  #expect(group.representatives(currentID: "other") == [available, bonus, trailer])
  #expect(group.representatives(currentID: selected.id) == [selected, bonus, trailer])
  #expect(EpisodeSection(id: "0", items: []).title == "特别篇")
  #expect(selected.detailPlayTitle(position: nil) == "播放 第 3 集")
  #expect(selected.detailPlayTitle(position: 823) == "继续播放 第 3 集 · 13:43")
  #expect(bonus.detailPlayTitle(position: 3720) == "继续播放 · 01:02:00")
}

@Test func quickPickerKeepsTheCurrentRangeWhenReversingAndRejectsUnknownEpisodes() {
  let rows = (1...1024).map { numberInSeason in
    var clip = Clip()
    clip.id = String(numberInSeason)
    clip.episode = String(numberInSeason)
    clip.season = "2"
    clip.playable = numberInSeason != 513
    return clip
  }
  let pages = EpisodePages(rows: rows)
  #expect(pages.count == 35)
  #expect(pages.page(containing: "900") == 29)
  #expect(pages.range(29) == "871–900 集")
  #expect(pages.entries(29, reversed: true).first?.id == "900")
  #expect(pages.entries(29, reversed: false).first?.id == "871")
  #expect(pages.entries(34, reversed: false).count == 4)
  #expect(pages.match(" 1024 ") == rows.last)
  #expect(pages.match("1025") == nil)
  #expect(pages.match("-1") == nil)
  #expect(pages.match("513")?.episodeBlock == "暂不可播")
}

@Test func completedEpisodeDoesNotSkipMissingEpisodesOrInaccessibleFiles() {
  var clip = Clip()
  clip.id = "1"
  clip.season = "1"
  clip.episode = "1"
  clip.playable = true
  clip.technical = "mp4 · H264 / AAC · 1440.0 秒"
  #expect(clip.episodeDuration == "24 分钟")
  var next = clip
  next.id = "2"
  next.episode = "2"
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == clip)
  clip.progress.watched = true
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == next)
  next.playable = false
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == clip)
  next.playable = true
  next.episode = "3"
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == clip)
  next.season = "2"
  next.episode = "1"
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == next)
}

private func sampleEpisodes() -> [Clip] {
  let library = UUID().uuidString
  return (1...36).map { number in
    var item = Clip()
    item.id = UUID().uuidString
    item.libraryID = library
    item.series = "潮汐来信"
    item.workKey = "series"
    item.title = item.series
    item.season = number == 36 ? "2" : "1"
    item.episode = number == 36 ? "1" : String(number)
    item.path = "episode-\(number).mkv"
    item.playable = number != 2
    item.reason = item.playable ? "" : "等待入库"
    item.progress.watched = number == 1
    item.progress.position = number == 3 ? 150 : 0
    item.progress.duration = 1500
    item.fields = [
      ("directors", "导演"), ("actors", "演员"), ("rating", "9.1"), ("summary", "剧情简介"),
      ("episodeSummary", "分集简介"), ("episodeTitle", number == 1 ? "灯塔" : ""),
      ("genres", "奇幻"), ("still", "/images/still.jpg"),
    ].map { key, value in
      .with {
        $0.key = key
        $0.value = value
      }
    }
    return item
  }
}

@Test func exactSeriesPreservesRecentVersionAcrossPages() async throws {
  let rows = sampleEpisodes()
  var recent = rows[2]
  recent.progress.itemID = rows[0].id
  var other = rows[3]
  other.workKey = "different year"
  let result = try await EpisodeSection.load(library: recent.libraryID, clip: recent) { request in
    #expect(request.sort == "last_watch_desc" && request.exactSeries == recent.series)
    #expect(request.includeProgress && request.skipStats)
    var response = Mymedia_V1_CatalogResponse()
    if request.after.isEmpty {
      response.items = [recent, other]
      response.next = "second"
    } else {
      #expect(request.after == "second")
      response.items = [recent, rows[35], rows[0]]
    }
    return response
  }
  #expect(result.rows == [rows[0], recent, rows[35]])
  #expect(result.last == rows[0])
}

@Test func pickerAcceptsUnavailableDetailsAndBlocksUnavailablePlayback() {
  let rows = sampleEpisodes()
  let pages = EpisodePages(rows: rows)
  var navigation = EpisodeNavigation(page: 0)
  func resolve(_ row: Clip?, playing: Bool = true, downloaded: Bool = false) -> Clip? {
    navigation.resolve(
      row, in: pages, playing: playing, offline: true, downloaded: { _ in downloaded })
  }
  #expect(resolve(nil) == nil)
  #expect(navigation.error.contains(pages.rangeHint))
  #expect(resolve(rows[1]) == nil)
  #expect(navigation.error.contains("等待入库"))
  #expect(resolve(rows[1], playing: false) == rows[1])
  #expect(resolve(rows[2]) == nil)
  #expect(navigation.error.contains("尚未下载"))
  #expect(resolve(rows[2], downloaded: true) == rows[2])
  navigation.show(1, highlight: rows[33].id)
  #expect(navigation.page == 1 && navigation.located == rows[33].id && navigation.error.isEmpty)
  #expect(pages.range(2).isEmpty && pages.entries(-1, reversed: true).isEmpty)
}

#if os(macOS)
  @MainActor @Test func detailPanelsAndEpisodeRailsRenderWithoutServer() async throws {
    let rows = sampleEpisodes()
    let client = PlaybackClient(address: "file:///isolated-" + UUID().uuidString)
    for panel in ClipDetail.DetailPanel.allCases {
      let item = panel == .playback ? rows[1] : rows[2]
      try await render(
        NavigationStack {
          ClipDetail(
            client: client, library: item.libraryID, clip: item, panel: panel, episodes: rows)
        })
    }
    try await render(
      DetailHero(client: client, item: rows[2], episodes: rows, position: 150) { _ in })
  }

  @MainActor @Test func quickEpisodesRenderForBrowsingPlaybackAndEmptySeasons() async throws {
    let rows = sampleEpisodes()
    let client = PlaybackClient(address: "file:///isolated-" + UUID().uuidString)
    for playing in [true, false] {
      try await render(
        QuickEpisodes(
          client: client, episodes: rows, current: rows[2], playing: playing, resume: rows[0]
        ) { _ in Issue.record("浏览不得启动播放") })
    }
    try await render(
      QuickEpisodes(client: client, episodes: [], current: rows[0], playing: true) { _ in })
  }
#endif

@Test func detailUsesNumberedEpisodesAndOnlyAvailableRatings() {
  var episode = sampleEpisodes()[0]
  #expect(episode.episodeCaption == "1. 灯塔")
  #expect(sampleEpisodes()[1].episodeCaption == "第 2 集")
  #expect(episode.detailMetadata == "25 分钟")
  episode.provider = "tmdb"
  episode.fields.append(
    .with {
      $0.key = "tmdbScore"
      $0.value = "9.1"
    })
  episode.fields.append(
    .with {
      $0.key = "imdbScore"
      $0.value = "7.3"
    })
  #expect(episode.detailScores.map(\.source) == ["TMDB", "IMDb"])
  #expect(episode.detailScores.map(\.value) == ["9.1", "7.3"])
  #expect(Clip().detailScores.isEmpty)
  #expect(Clip().detailMetadata.isEmpty)
}

@Test func productionNotesSkipMissingAndRepeatedTitles() {
  var episode = sampleEpisodes()[0]
  #expect(episode.productionNotes.isEmpty)
  let title = episode.series
  episode.fields += [("original", title), ("country", "日本"), ("companies", "工作室")].map { key, value in
    .with {
      $0.key = key
      $0.value = value
    }
  }
  #expect(episode.productionNotes == ["日本", "制作  工作室"])
}

@Test func episodeMetadataUsesAirDateAndScannedQualityBeforePlayback() {
  var clip = Clip()
  clip.technical = "mp4 · h264 / aac · 1435.8 秒 · 1080p"
  clip.fields = [
    ("date", "2026-10-07"), ("episodeAirDate", "2026-12-16"),
    ("genres", "动画、喜剧"), ("tags", "动画,2026年10月,1920×1080,奇幻,1080p"),
  ].map { key, value in
    .with {
      $0.key = key
      $0.value = value
    }
  }
  #expect(clip.detailMetadata == "24 分钟  ·  2026年12月16日  ·  1080p")
  #expect(clip.detailTags == "动画、喜剧、奇幻")
  clip.fields.removeAll { $0.key == "episodeAirDate" }
  clip.technical = "HEVC · 3840 × 2160"
  #expect(clip.detailMetadata == "2026年10月7日  ·  2160p")
}

@Test func detailUsesSelectedEpisodeAndMeasuredRuntime() {
  var item = sampleEpisodes()[0]
  item.technical = "1420.032 秒 · 1080p"
  #expect(item.episodeDuration == "24 分钟")
  #expect(item.detailEpisodeTitle == "第 1 季 · 第 1 集 - 灯塔")
  #expect(sampleEpisodes()[1].detailEpisodeTitle == "第 1 季 · 第 2 集")
  #expect(Clip().detailEpisodeTitle.isEmpty)
  var first = item
  first.id = "a"
  first.title = "甲"
  first.series = first.title
  first.fields.removeAll()
  var second = item
  second.id = "b"
  second.title = "乙"
  second.series = second.title
  #expect(Clip.relatedWorks([first, second, item], excluding: item).map(\.id) == ["b", "a"])
}
