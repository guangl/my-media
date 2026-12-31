import Foundation
import MyMediaAPI
import Testing

@testable import MyMediaKit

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
  for query in ["1", "第 ０１ 集", "E001"] {
    #expect(EpisodeIndex.matches(rows, query: query, status: .all) == [rows[0]])
  }
  #expect(EpisodeIndex.matches(rows, query: " 海边 ", status: .unfinished) == [rows[1]])
  #expect(EpisodeIndex.matches(rows, query: "café", status: .all) == [rows[1]])
  #expect(EpisodeIndex.matches(rows, query: "", status: .watched) == [rows[0]])
  #expect(EpisodeIndex.matches(rows, query: "2", status: .watched).isEmpty)
  #expect(EpisodeIndex.matches(rows, query: "900", status: .all).isEmpty)
}

@Test func episodeFinderUsesTheCompleteLocalSeasonWithoutRequestingOtherSeasons() async throws {
  var rows = episodeRows()
  rows[4].season = "2"
  var manual = rows[0]
  manual.id = "manual"
  let index = EpisodeIndex(
    current: manual, season: "1", episodes: rows + [manual],
    totals: [
      .with {
        $0.season = "1"
        $0.count = 4
      },
      .with {
        $0.season = "2"
        $0.count = 800
      },
    ])
  #expect(!index.incomplete)
  let visible = try await index.load { _ in
    Issue.record("A complete season must remain searchable offline")
    throw URLError(.notConnectedToInternet)
  }
  #expect(visible == [manual] + rows[1...3])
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
  let index = EpisodeIndex(
    current: rows[0], season: "2", episodes: [rows[0]],
    totals: [
      .with {
        $0.season = "2"
        $0.count = 3
      }
    ])
  #expect(index.incomplete && index.local.isEmpty)
  let visible = try await index.load { request in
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
  #expect(visible == Array(rows.dropFirst()))
  #expect(EpisodeIndex.matches(visible, query: "900", status: .all).first?.id == rows[3].id)
}

@Test func episodeFinderRejectsStuckCursorsWithoutLosingTheWindow() async {
  let rows = episodeRows()
  let index = EpisodeIndex(
    current: rows[0], season: "1", episodes: rows,
    totals: [
      .with {
        $0.season = "1"
        $0.count = 80
      }
    ])
  await #expect(throws: URLError.self) {
    try await index.load { _ in .with { $0.next = "stale" } }
  }
  #expect(index.local == rows)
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
        catalog: CatalogClient("file:///offline"), episodes: rows, current: rows[1], totals: [],
        select: { _ in }),
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_EPISODE_FINDER_SNAPSHOT"])
  }
#endif
