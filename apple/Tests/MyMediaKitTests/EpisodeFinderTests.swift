import Foundation
import MyMediaAPI
import Testing

@testable import MyMediaKit

private func finderRows() -> [Clip] {
  var rows = episodeRows(count: 5)
  for index in rows.indices { rows[index].workKey = "series-2026" }
  rows[0].progress.watched = true
  rows[0].progress.position = 1300
  rows[1].progress.position = 320
  rows[1].fields.append(
    .with {
      $0.key = "episodeTitle"
      $0.value = "远航 · Voyage"
    })
  rows[2].episode = "12"
  rows[2].playable = false
  rows[3].season = "2"
  rows[3].episode = "02"
  rows[4].season = "2"
  rows[4].episode = ""
  rows[4].title = "访谈"
  return rows
}

@Test func finderMatchesExactNumbersAcrossSeasonsAndCombinesProgressWithTitles() {
  let rows = finderRows()
  let index = EpisodeIndex(rows, current: rows[0])
  func matches(_ text: String, _ status: EpisodeIndex.Status = .all) -> [Clip] {
    index.results(query: text, status: status).flatMap(\.items)
  }
  #expect(matches("第 2 集") == [rows[1], rows[3]])
  #expect(matches(" Ｓ０２ｅ２ ") == [rows[3]])
  #expect(matches("E002", .playing) == [rows[1]])
  #expect(matches("  voyage ", .playing) == [rows[1]])
  #expect(matches("远航", .watched).isEmpty)
  #expect(matches("访谈") == [rows[4]])
  #expect(matches("", .watched) == [rows[0]])
  #expect(matches("", .playing) == [rows[1]])
  #expect(matches("", .new) == Array(rows.suffix(3)))
  #expect(matches("12") == [rows[2]])
  #expect(matches("S99E02").isEmpty)
  #expect(index.uniqueMatch(query: "第 2 集", status: .all) == nil)
  #expect(index.uniqueMatch(query: "第 2 集", status: .playing) == rows[1])
  #expect(index.uniqueMatch(query: " ", status: .playing) == nil)
  #expect(index.uniqueMatch(query: "S02E02", status: .all) == rows[3])
  let season = index.scoped(to: "2")
  #expect(season?.uniqueMatch(query: "2", status: .all) == rows[3])
  #expect(season?.uniqueMatch(query: "S01E02", status: .all) == nil)
  #expect(season?.scoped(to: nil) == nil)
  #expect(season?.scoped(to: "1") == nil)
  #expect(index.scoped(to: nil)?.seasons.count == 2)
}

@Test func finderUsesTheStripVersionAndKeepsSeparateUnnumberedEpisodes() {
  let rows = finderRows()
  var selected = rows[1]
  selected.id = "manual"
  var available = rows[2]
  available.id = "playable"
  available.playable = true
  var bonus = rows[4]
  bonus.id = "bonus"
  var other = rows[0]
  other.id = "other-work"
  other.workKey = "series-2024"
  var foreign = rows[0]
  foreign.id = "other-library"
  foreign.libraryID = "other"
  var unknown = rows[0]
  unknown.id = "unknown"
  unknown.workKey = ""
  let index = EpisodeIndex(
    [other, foreign, unknown] + rows + [selected, available, bonus], current: selected)
  #expect(
    index.seasons.flatMap(\.items) == [rows[0], selected, available, rows[3], rows[4], bonus])
}

@Test func finderReadsEveryCompactPageBeforeSearchingOutsideTheVisibleStrip() async throws {
  let rows = episodeRows(count: 1024)
  let catalog = CatalogClient { request in
    #expect(request.libraryID == rows[0].libraryID && request.exactSeries == rows[0].series)
    #expect(request.episodeIndex && request.displayOnly && request.includeProgress)
    #expect(request.episodeAnchor.isEmpty && request.sort == "last_watch_desc")
    return .with { page in
      switch request.after {
      case "":
        page.items = Array(rows[500..<1000])
        page.next = "second"
      case "second":
        page.items = Array(rows[0..<500])
        page.next = "last"
      default:
        #expect(request.after == "last")
        page.items = Array(rows[999...])
      }
    }
  }
  let index = try await EpisodeIndex.load(
    catalog: catalog, current: rows[4], episodes: Array(rows.prefix(12)),
    window: EpisodeWindow(seasons: [
      .with {
        $0.season = "1"
        $0.count = 1024
      }
    ]))
  #expect(index.seasons.flatMap(\.items) == rows)
  #expect(index.results(query: "1024", status: .all).first?.items == [rows[1023]])
}

@Test func finderOnlyReusesAStripWithVerifiedSeasonTotals() async throws {
  let rows = episodeRows(count: 2)
  var alternate = rows[0]
  alternate.id = "manual"
  let catalog = CatalogClient { _ in throw URLError(.notConnectedToInternet) }
  let window = EpisodeWindow(seasons: [
    .with {
      $0.season = "1"
      $0.count = 2
    }
  ])
  let index = try await EpisodeIndex.load(
    catalog: catalog, current: alternate, episodes: rows + [alternate], window: window)
  #expect(index.seasons.first?.items == [alternate, rows[1]])
  await #expect(throws: URLError.self) {
    try await EpisodeIndex.load(
      catalog: catalog, current: rows[0], episodes: rows, window: EpisodeWindow())
  }
}

@Test func finderRejectsMissingEpisodesWhenPlaybackOrderChangesBetweenPages() async {
  let rows = episodeRows(count: 2)
  let catalog = CatalogClient { _ in .with { $0.items = [rows[0]] } }
  let window = EpisodeWindow(seasons: [
    .with {
      $0.season = rows[0].season
      $0.count = 2
    }
  ])
  await #expect(throws: URLError.self) {
    try await EpisodeIndex.load(
      catalog: catalog, current: rows[0], episodes: [rows[0]], window: window)
  }
}

@Test func finderRejectsRepeatedCursorsInsteadOfShowingPartialMatches() async {
  let rows = finderRows()
  let catalog = CatalogClient { _ in
    .with {
      $0.items = rows
      $0.next = "repeated"
    }
  }
  await #expect(throws: URLError.self) {
    try await EpisodeIndex.load(
      catalog: catalog, current: rows[0], episodes: rows, window: EpisodeWindow(following: "next"))
  }
}

#if os(macOS)
  @Test(ExclusiveAppKitInput())
  @MainActor func finderJumpsToTheMatchingIDOutsideTheVisibleSeason() async throws {
    let rows = finderRows()
    let catalog = CatalogClient { _ in .with { $0.items = rows } }
    var selected = ""
    let screen = SubscriptionWindow(
      EpisodeFinder(
        catalog: catalog, current: rows[0], episodes: Array(rows.prefix(3)),
        window: EpisodeWindow(following: "next"), select: { selected = $0 }),
      width: 400)
    defer { screen.close() }
    try await screen.wait("both seasons") { screen.rows >= rows.count && !screen.fields.isEmpty }
    try screen.fill("S02E02")
    try await screen.wait("one episode") { (1...2).contains(screen.rows) }
    #expect(selected.isEmpty)
    try screen.press(row: screen.rows - 1, fromStart: 44)
    try await screen.wait("selected second season") { selected == rows[3].id }
  }

  @Test @MainActor func finderRendersAcrossSeasonsAndWhenTheIndexIsUnavailable() async throws {
    let titles = ["初夏", "渔火", "灯塔来信", "潮间带", "远航", "归港", "旧船坞", "一点星光"]
    let rows = episodeRows(count: titles.count).enumerated().map { index, item in
      var row = item
      row.season = index < 5 ? "1" : "2"
      row.episode = String(index % 5 + 1)
      row.progress.watched = index < 3
      row.progress.position = index == 3 ? 920 : 0
      row.playable = index != 7
      row.fields.append(
        .with {
          $0.key = "episodeTitle"
          $0.value = titles[index]
        })
      return row
    }
    let catalog = CatalogClient { _ in .with { $0.items = rows } }
    let offline = CatalogClient { _ in throw URLError(.notConnectedToInternet) }
    let snapshot = ProcessInfo.processInfo.environment["MYMEDIA_EPISODE_FINDER_PROOF"]
    for (source, path) in [(catalog, snapshot), (offline, nil)] {
      try await render(
        EpisodeFinder(
          catalog: source, current: rows[3], episodes: rows, window: EpisodeWindow(),
          select: { _ in }), snapshot: path)
    }
  }
#endif

@Test func episodeFinderOnlyLocksDetailActionsForPendingSelections() {
  #expect(!EpisodeWindow.selectsEpisode(""))
  #expect(!EpisodeWindow.selectsEpisode("start:prefetch"))
  #expect(EpisodeWindow.selectsEpisode("selected-file"))
}

@Test func episodeFinderSearchesNumbersTitlesAndProgressWithinOneSeason() {
  var rows = episodeRows(count: 13)
  rows[0].progress.watched = true
  rows[1].progress.position = 95
  rows[1].fields.append(
    .with {
      $0.key = "episodeTitle"
      $0.value = "海边的 Café"
    })
  let index = EpisodeIndex(rows, current: rows[0])
  func matches(_ query: String, _ status: EpisodeIndex.Status) -> [Clip] {
    index.results(query: query, status: status).flatMap(\.items)
  }
  for query in ["1", "第 ０１ 集", "E001"] {
    #expect(matches(query, .all) == [rows[0]])
  }
  #expect(matches(" 海边 ", .unfinished) == [rows[1]])
  #expect(matches("café", .all) == [rows[1]])
  #expect(matches("", .watched) == [rows[0]])
  #expect(matches("2", .watched).isEmpty)
  #expect(matches("900", .all).isEmpty)
}

@Test func episodeFinderUsesTheCompleteLocalSeasonWithoutRequestingOtherSeasons() async throws {
  var rows = episodeRows()
  rows[4].season = "2"
  var manual = rows[0]
  manual.id = "manual"
  let window = EpisodeWindow(seasons: [
    .with {
      $0.season = "1"
      $0.count = 4
    },
    .with {
      $0.season = "2"
      $0.count = 800
    },
  ])
  let catalog = CatalogClient { _ in
    Issue.record("A complete season must remain searchable offline")
    throw URLError(.notConnectedToInternet)
  }
  let index = try await EpisodeIndex.load(
    catalog: catalog, current: manual, episodes: rows + [manual], window: window, season: "1")
  #expect(index.seasons.flatMap(\.items) == [manual] + rows[1...3])
  #expect(index.scoped(to: nil) == nil)
}

@Test func episodeFinderResolvesDistantMatchesAcrossPagesAndRejectsNamesakes() async throws {
  var rows = episodeRows(count: 4, season: "2")
  for index in rows.indices { rows[index].workKey = "original" }
  rows[0].season = "1"
  rows[3].episode = "900"
  var otherLibrary = rows[1]
  otherLibrary.libraryID = "another"
  var otherWork = rows[2]
  otherWork.id = "remake"
  otherWork.workKey = "remake"
  var otherSeries = rows[1]
  otherSeries.id = "different"
  otherSeries.series = "另一部剧"
  let window = EpisodeWindow(seasons: [
    .with {
      $0.season = "2"
      $0.count = 3
    }
  ])
  let catalog = CatalogClient { [rows, otherLibrary, otherWork, otherSeries] request in
    #expect(request.libraryID == rows[0].libraryID && request.exactSeries == rows[0].series)
    #expect(request.episodeIndex && request.displayOnly && request.includeProgress)
    #expect(request.episodeAnchor.isEmpty && request.skipStats)
    #expect(request.criteria.map(\.key) == ["season"] && request.criteria[0].value == "2")
    if request.after.isEmpty {
      return .with {
        $0.items = [rows[0], otherLibrary, otherWork, otherSeries, rows[2]]
        $0.next = "more"
      }
    }
    #expect(request.after == "more")
    return .with { $0.items = [rows[3], rows[1], rows[2]] }
  }
  let index = try await EpisodeIndex.load(
    catalog: catalog, current: rows[0], episodes: [rows[0]], window: window, season: "2")
  #expect(index.seasons.flatMap(\.items) == Array(rows.dropFirst()))
  #expect(index.uniqueMatch(query: "900", status: .all)?.id == rows[3].id)
}

@Test func episodeFinderRejectsStuckCursorsWithoutLosingTheWindow() async {
  let rows = episodeRows()
  let window = EpisodeWindow(seasons: [
    .with {
      $0.season = "1"
      $0.count = 80
    }
  ])
  await #expect(throws: URLError.self) {
    try await EpisodeIndex.load(
      catalog: CatalogClient { _ in .with { $0.next = "stale" } },
      current: rows[0], episodes: rows, window: window, season: "1")
  }
  #expect(EpisodeIndex(rows, current: rows[0]).seasons.first?.items == rows)
}

@Test func offlineSelectionRequiresTheSameEpisodeFileAndATransportFailure() {
  var row = episodeRows()[0]
  row.revision = "5"
  row.playable = false
  let offline = URLError(.notConnectedToInternet)
  #expect(EpisodeIndex.offlineTarget(row, for: row, after: offline)?.playable == true)
  #expect(EpisodeIndex.offlineTarget(row, for: row, after: URLError(.badServerResponse)) == nil)
  #expect(EpisodeIndex.offlineTarget(row, for: row, after: URLError(.cancelled)) == nil)
  for path in [\Clip.id, \.libraryID, \.workKey, \.season, \.episode, \.revision] {
    var copy = row
    copy[keyPath: path] += "1"
    #expect(EpisodeIndex.offlineTarget(copy, for: row, after: offline) == nil)
  }
}

#if os(macOS)
  @Test @MainActor func episodeFinderRendersSeasonAndProgressOffline() async throws {
    var rows = episodeRows(count: 8)
    rows[0].progress.watched = true
    rows[1].progress.position = 190
    rows[3].playable = false
    rows[7].season = "2"
    for (index, title) in ["启航", "清晨的海岸", "远方来信", "潮汐", "灯塔以南", "风暴", "晴空"].enumerated() {
      rows[index].fields.append(
        .with {
          $0.key = "episodeTitle"
          $0.value = title
        })
    }
    try await render(
      EpisodeFinder(
        catalog: CatalogClient("file:///offline"), current: rows[1], episodes: rows,
        window: EpisodeWindow(),
        select: { _ in }),
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_EPISODE_FINDER_SNAPSHOT"])
  }
#endif
