import Foundation
import MyMediaAPI
import SwiftUI
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
#endif

private func episodeRows(count: Int = 5, season: String = "1") -> [Clip] {
  let library = UUID().uuidString
  return (1...count).map { number in
    var item = Clip()
    item.id = UUID().uuidString
    item.libraryID = library
    item.series = "蓝色海岸"
    item.title = item.series
    item.playable = true
    item.season = season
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
  let single = EpisodeWatchStates(rows, current: rows[0], watched: true)
  #expect(single.season == [true, false] && single.series.isEmpty)
  rows[4].season = "2"
  let current = rows[0]
  var states = EpisodeWatchStates(rows, current: current, watched: false)
  #expect(states.season == [false] && states.series == [false])
  rows[4].progress.watched = true
  states = EpisodeWatchStates(rows, current: current, watched: false)
  #expect(states.season == [false] && states.series == [true, false])
  states = EpisodeWatchStates(rows, current: current, watched: true)
  #expect(states.season == [false, true])
  for index in rows.indices { rows[index].progress.watched = true }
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
    try await DetailPlayback.mark(item, scope: "item", watched: watched) { request in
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
  try await DetailPlayback.mark(item, scope: "season", watched: true) { request in
    #expect(request.action == "mark" && request.itemID == item.id)
    #expect(request.scope == "season" && request.watched)
    var response = WatchReply()
    response.affected = 12
    return response
  }
  do {
    try await DetailPlayback.mark(item, scope: "series", watched: false) { request in
      #expect(request.scope == "series" && !request.watched)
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
  @Test @MainActor func desktopBackdropKeepsDetailsAlignedWithOrWithoutJacket() {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    func height(_ item: Clip) -> CGFloat {
      let hero = DetailHero(
        client: client, item: item, episodes: [], position: nil, artworkHeight: 560,
        play: { _ in }, controls: { EmptyView() })
      return NSHostingView(rootView: hero.frame(width: 1100)).fittingSize.height
    }
    var item = Clip()
    item.provider = "av"
    item.title = "TEST-001"
    item.thumbnail = "/images/posters/sample.webp"
    let posterHeight = height(item)
    item.fields.append(
      .with {
        $0.key = "backdrop"
        $0.value = "/images/backdrop.webp"
      })
    #expect(height(item) == posterHeight)

    // Make the description taller than the poster so it determines the header height.
    item.fields.append(
      .with {
        $0.key = "title"
        $0.value = Array(repeating: "作品标题", count: 12).joined(separator: "\n")
      })
    let withPoster = height(item)
    item.thumbnail = ""
    #expect(withPoster == height(item))
  }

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
            report: report, currentID: "mobile", rate: .constant(speed),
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
        ClipDetail(client: client, library: item.libraryID, clip: item)
      })
    try await render(
      EpisodePicker(
        client: client, episodes: rows, current: item,
        resume: nil, window: EpisodeWindow(), request: { _ in },
        controls: { EmptyView() }))
  }
#endif

#if os(macOS)
  @Test @MainActor func artworkAdaptsToViewportAndSeasonCountsOnlyVisibleEpisodes() {
    #expect(ClipDetail.artworkHeight(for: 600) == 480)
    #expect(ClipDetail.artworkHeight(for: 800) == 512)
    #expect(ClipDetail.artworkHeight(for: 1100) == 560)
    var rows = episodeRows()
    rows[0].progress.watched = true
    rows.append(rows[0])
    let visible = EpisodeSection(id: "1", items: rows).representatives(currentID: rows[0].id)
    #expect(EpisodeSection.progressLabel(for: visible) == "共 5 集 · 已看 1 · 未看 4")
  }
#endif

@Test func unseenLibraryWorkStartsWithFirstPlayableRegularEpisode() {
  let rows = episodeRows()
  var special = rows[0]
  special.season = "0"
  special.id = "special"
  var unavailable = rows[0]
  unavailable.playable = false
  unavailable.id = "missing"
  var state = DetailPlayback()
  state.refresh([special, unavailable] + rows, recent: nil, preserveSelection: false)
  #expect(state.selected == rows.first && state.lastPlayed == nil)
  state.selected = rows.last
  state.refresh(rows, recent: nil, preserveSelection: false)
  #expect(state.selected == rows.last)
  var exact = DetailPlayback()
  exact.refresh(rows, recent: nil, preserveSelection: true)
  #expect(exact.selected == nil)
  var unseasoned = rows[0]
  unseasoned.season = ""
  var single = DetailPlayback()
  single.refresh([unseasoned], recent: nil, preserveSelection: false)
  #expect(single.selected == unseasoned)
}

@Test func detailRefreshKeepsNewerTranslationWhenAnOlderPageArrivesLate() {
  var snapshot = episodeRows()[0]
  snapshot.revision = "9"
  var translated = snapshot
  translated.revision = "10"
  translated.fields.append(
    .with {
      $0.key = "episodeSummary"
      $0.value = "新的中文简介"
    })
  #expect(DetailPlayback.accepts(translated, replacing: snapshot))
  #expect(!DetailPlayback.accepts(snapshot, replacing: translated))
  #expect(!DetailPlayback.accepts(translated, replacing: episodeRows()[1]))
  #expect(DetailPlayback.accepts(translated, replacing: nil))
}

@Test func privateDetailOmitsQualityButKeepsTechnicalInfo() {
  var item = Clip()
  item.technical = "4K"
  #expect(item.detailMetadata.contains("4K"))
  item.provider = "av"
  #expect(!item.detailMetadata.contains("4K"))
  #expect(item.technical == "4K")
}

#if os(macOS)
  @MainActor private func scrollView(_ view: NSView) -> NSScrollView? {
    if let scroll = view as? NSScrollView { return scroll }
    for child in view.subviews {
      if let scroll = scrollView(child) { return scroll }
    }
    return nil
  }

  @Test @MainActor func lastEpisodeRemainsVisibleAfterCardWidthChanges() async throws {
    let rows = episodeRows(count: 24)
    func picker(_ season: [Clip], _ index: Int) -> some View {
      EpisodePicker(
        client: PlaybackClient(address: "file:///isolated"), episodes: season,
        current: season[index], resume: nil, window: EpisodeWindow(), request: { _ in },
        controls: { EmptyView() })
    }
    let host = NSHostingView(rootView: picker(rows, 23))
    host.sizingOptions = []
    let window = NSWindow(
      contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    func laidOutStrip() async throws -> NSScrollView {
      host.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(200))
      return try #require(scrollView(host))
    }
    for width in [760, 1180] {
      window.setContentSize(CGSize(width: width, height: 330))
      let scroll = try await laidOutStrip()
      let document = try #require(scroll.documentView)
      #expect(document.bounds.width > CGFloat(width))
      #expect(document.bounds.maxX - scroll.documentVisibleRect.maxX <= 5)
    }
    let strip = try #require(scrollView(host))
    let target = strip.documentVisibleRect.minX - strip.contentSize.width / 5
    strip.contentView.scroll(to: CGPoint(x: target, y: 0))
    try await Task.sleep(for: .milliseconds(200))
    #expect(strip.documentVisibleRect.minX >= target - 5)
    #expect(strip.documentVisibleRect.minX <= target + 5)
    let other = episodeRows(count: 24, season: "2")
    for _ in 0..<2 {
      host.rootView = picker(other, 0)
      let first = try await laidOutStrip()
      #expect(abs(first.documentVisibleRect.minX) <= 5)
      host.rootView = picker(rows, 23)
      let last = try await laidOutStrip()
      let document = try #require(last.documentView)
      #expect(document.bounds.maxX - last.documentVisibleRect.maxX <= 5)
    }
  }
#endif

@Test(arguments: [HomeRow(.recent).episodeEntry, EpisodeEntry.work, .exact])
@MainActor func reopeningSeriesRespectsEntryAndCompletion(entry: EpisodeEntry) async throws {
  var rows = episodeRows()
  for index in rows.indices { rows[index].progress.watched = true }
  rows[4].episode = "24"
  var page = EpisodeWindow.Page()
  page.items = [rows[4]]
  page.episodeRecent = rows[4].id
  page.episodeSeasons = [
    .with {
      $0.season = "1"
      $0.firstID = rows[0].id
      $0.count = 24
      $0.watched = 24
    }
  ]
  let (opening, preserve) = try await entry.load(clipID: rows[4].id) { anchor in
    if anchor == (entry == .work ? "recent" : rows[4].id) { return page }
    #expect(anchor == "start:" + rows[0].id)
    return .with { $0.items = Array(rows.prefix(4)) }
  }
  var state = DetailPlayback()
  state.refresh(opening.items, recent: nil, preserveSelection: preserve)
  #expect((state.selected ?? rows[4]) == (entry == .exact ? rows[4] : rows[0]))
  page.episodeSeasons[0].watched = 23
  let incomplete = try await entry.load(clipID: rows[4].id) { _ in page }
  #expect(incomplete.page == page)
  #expect(incomplete.preserveSelection == (entry != .work))
}
