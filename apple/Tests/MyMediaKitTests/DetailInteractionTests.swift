import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

private func episodeRows() -> [Clip] {
  let library = UUID().uuidString
  return (1...5).map { number in
    var item = Clip()
    item.id = UUID().uuidString
    item.libraryID = library
    item.series = "蓝色海岸"
    item.title = item.series
    item.playable = true
    item.season = "1"
    item.episode = String(number)
    item.fields = [
      ("genres", "剧情、奇幻"), ("rating", "8.3"), ("tmdbScore", "8"), ("tmdbVotes", "234"),
      ("imdbScore", "7.8"), ("bangumiScore", "8.6"),
    ].map { key, value in
      .with {
        $0.key = key
        $0.value = value
      }
    }
    return item
  }
}

@Test func changingEpisodesKeepsRelatedWorksLoaded() {
  var rows = episodeRows()
  #expect(rows[0].relatedWorkKey == rows[1].relatedWorkKey)
  rows[0].workKey = "separate-work"
  #expect(rows[0].relatedWorkKey != rows[1].relatedWorkKey)
  rows[1].series = ""
  #expect(rows[1].relatedWorkKey == rows[1].id)
}

@Test func watchMenuReflectsEachScopeAndCurrentResumeState() {
  var rows = episodeRows()
  rows[4].season = "2"
  let current = rows[0]
  var states = EpisodeWatchStates(rows, current: current, watched: false)
  #expect(states.season == [false] && states.series == [false])
  rows[4].progress.watched = true
  states = EpisodeWatchStates(rows, current: current, watched: false)
  #expect(states.season == [false] && states.series == [true, false])
  states = EpisodeWatchStates(rows, current: current, watched: true)
  #expect(states.season == [false, true])
  for i in rows.indices { rows[i].progress.watched = true }
  states = EpisodeWatchStates(rows, current: current, watched: true)
  #expect(states.season == [true] && states.series == [true])
  states = EpisodeWatchStates([], current: current, watched: false)
  #expect(states.season.isEmpty && states.series.isEmpty)
}

@Test func playbackTracksRealStartsAndRetainsBrowsingAcrossRefreshes() {
  var rows = episodeRows()
  var state = DetailPlayback()
  state.refresh(rows, recent: rows[1], preserveSelection: false)
  #expect(state.selected == rows[1])
  state.selected = rows[3]
  state.refresh(rows, recent: rows[1], preserveSelection: false)
  #expect(state.selected == rows[3] && state.lastPlayed == rows[1])
  state.begin(restart: true)
  #expect(state.showing && state.fromStart && state.lastPlayed == rows[1])
  state.didPlay(rows[3])
  state.didPlay(rows[2])
  #expect(state.lastPlayed == rows[2])
  rows[2].progress.watched = true
  state.refresh(rows, recent: rows[1], preserveSelection: false)
  #expect(state.selected?.id == rows[2].id)
  state.showing = false
  state.refresh(rows, recent: rows[2], preserveSelection: false)
  #expect(state.lastPlayed == rows[2] && state.selected == rows[3])
  state.begin(restart: false)
  #expect(!state.fromStart)
  state.didPlay(rows[4])
  state.showing = false
  state.refresh([], recent: nil, preserveSelection: true)
  #expect(state.selected == rows[4])
}

@Test func explicitSearchSelectionAndRailPagingStayWithinSeason() {
  let rows = episodeRows()
  var state = DetailPlayback()
  state.selected = rows[2]
  state.refresh(rows, recent: rows[0], preserveSelection: true)
  #expect(state.selected == rows[2] && state.lastPlayed == rows[0])
  #expect(EpisodeSection.target(in: rows, from: rows[2].id, offset: -4) == rows.first?.id)
  #expect(EpisodeSection.target(in: rows, from: rows[2].id, offset: 4) == rows.last?.id)
  #expect(EpisodeSection.target(in: rows, from: rows[2].id, offset: 1) == rows[3].id)
  #expect(EpisodeSection.target(in: rows, from: "", offset: 1) == nil)
}

@Test @MainActor func singleEpisodeMarkTargetsOnlyTheSelectedItem() async throws {
  let item = episodeRows()[1]
  for watched in [true, false] {
    var calls = 0
    _ = try await DetailPlayback.mark(item, scope: "item", watched: watched) { request in
      calls += 1
      #expect(request.action == "mark")
      #expect(request.itemID == item.id)
      #expect(request.scope == "item")
      #expect(request.watched == watched)
      return WatchReply.with { $0.affected = 1 }
    }
    #expect(calls == 1)
  }
}

@Test @MainActor func seasonMarkSendsSelectedEpisodeAndPropagatesErrors() async throws {
  let item = episodeRows()[1]
  let message = try await DetailPlayback.mark(item, scope: "season", watched: true) { request in
    #expect(request.action == "mark" && request.itemID == item.id)
    #expect(request.scope == "season" && request.watched)
    var response = WatchReply()
    response.affected = 12
    return response
  }
  #expect(message == "更新了 12 条观看状态")
  do {
    _ = try await DetailPlayback.mark(item, scope: "before", watched: false) { request in
      #expect(request.scope == "before" && !request.watched)
      throw URLError(.notConnectedToInternet)
    }
    Issue.record("断网时不应报告标记成功")
  } catch URLError.notConnectedToInternet {}
}

@Test @MainActor func versionChangesValidateFilesAndOnlyReloadAfterSuccessfulSave() async {
  let actions = VersionActions()
  let item = episodeRows()[0]
  let accepted = await actions.select(item.id) { identifier in
    #expect(actions.busy && identifier == item.id)
    return item
  }
  #expect(accepted == item && !actions.busy && !actions.failed)
  let mismatch = await actions.select("different") { _ in item }
  #expect(mismatch == nil && actions.failed && !actions.busy)
  actions.failed = false
  let missing = await actions.select(item.id) { _ in
    var unavailable = item
    unavailable.playable = false
    return unavailable
  }
  #expect(missing == nil && actions.failed)
  actions.failed = false
  await actions.prefer { #expect(actions.busy) }
  #expect(actions.revision == 1 && !actions.busy && !actions.failed)
  await actions.prefer { throw URLError(.badServerResponse) }
  #expect(actions.revision == 1 && !actions.busy && actions.failed)
}

#if os(macOS)
  @Test @MainActor func detailSynopsisPreviewsThreeLinesOnlyWhenNeeded() {
    func height(_ lines: Int) -> CGFloat {
      let text = Array(repeating: "分集简介", count: lines).joined(separator: "\n")
      let view = DetailSynopsis(text: text).frame(width: 300).lineLimit(3)
      return NSHostingView(rootView: view).fittingSize.height
    }
    #expect(height(0) == 0)
    #expect(height(6) == height(3))
    #expect(height(2) < height(3))
    #expect(!DetailSynopsis.needsExpansion(full: 60, preview: 60))
    #expect(!DetailSynopsis.needsExpansion(full: 60, preview: 0))
    #expect(DetailSynopsis.needsExpansion(full: 84, preview: 60))
  }

  @Test @MainActor func rendersExpandedVersionChoicesAndAutomaticRateHints() async throws {
    let files = ["original", "mobile", "missing"].map { name in
      Versions.File(
        id: name, revision: "r1", path: name + ".mkv", technical: "HEVC",
        bytes: 42_000, mbps: 13, playable: name != "missing")
    }
    let report = Versions(versions: files, preferred: "mobile", recommended: "original")
    try await render(
      VStack {
        ForEach([0, 80], id: \.self) { speed in
          VersionChoices(
            report: report, currentID: "mobile", rate: .constant(-1),
            automaticLimit: speed == 0 ? nil : speed,
            select: { _ in Issue.record("查看版本不应切换") },
            prefer: { _, _ in Issue.record("查看版本不应保存偏好") })
        }
      })
  }

  @Test @MainActor func rendersProviderScoresEpisodeSummaryAndPaginatedRelatedWorks() async throws {
    let rows = episodeRows()
    let item = rows[0]
    let client = PlaybackClient(address: "file:///isolated-" + UUID().uuidString)
    #expect(item.detailImage("https://image.tmdb.org/t/p/w500/still.jpg", client: client) != nil)
    try await render(
      NavigationStack {
        VStack {
          ClipInfo(item: item)
          EpisodeSummary(
            client: client, clip: item,
            fetch: { _, library, ids in
              #expect(library == item.libraryID && ids == [item.id])
              return [
                item.id: WorkSummary(
                  seasons: 1, episodes: 5, specials: 0, watched: 3, missing: 0,
                  upcoming: "2027-01-01", fresh: true, versions: 2)
              ]
            })
          WorkExtras(
            client: client, library: item.libraryID, item: item,
            fetch: { _, request in
              #expect(request.sort == "rating_desc")
              #expect(request.criteria.contains { $0.key == "genres" && $0.value == "剧情" })
              var response = Mymedia_V1_CatalogResponse()
              if request.after.isEmpty {
                response.items = [item]
                response.next = "more"
              } else {
                #expect(request.after == "more")
                var other = rows[1]
                other.title = "潮汐来信"
                other.series = ""
                response.items = [other]
              }
              return response
            })
        }
      })
    try await render(
      NavigationStack {
        ClipDetail(client: client, library: item.libraryID, clip: item, panel: .cast)
      })
    try await render(
      EpisodePicker(
        client: client, episodes: rows, current: item,
        selected: .constant(nil), resume: nil
      ) { EmptyView() })
  }
#endif
