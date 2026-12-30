import Foundation
import MyMediaAPI
import SwiftUI
import Testing

@testable import MyMediaKit

@Test func oldUpdateShelvesCollapseAtFirstPosition() throws {
  var added = HomeRow(.legacyAdded)
  added.enabled = false
  added.grid = true
  added.limit = 7
  var followed = HomeRow(.legacyFollowing)
  followed.enabled = false
  var updated = HomeRow(.legacyUpdated)
  func restore() throws -> [HomeRow] {
    HomeRow.restore(try JSONEncoder().encode([added, HomeRow(.next), followed, updated]))
  }
  let rows = try restore()
  #expect(rows.prefix(2).map(\.id) == [.recent, .next])
  #expect(rows.filter { $0.id == .recent }.count == 1)
  #expect(!rows.contains { $0.id.isLegacy })
  #expect(rows[0].enabled && rows[0].grid && rows[0].limit == 7)
  #expect(rows[0].title == "最近入库")
  updated.enabled = false
  #expect(try !restore()[0].enabled)
  #expect(HomeRow.restore(try JSONEncoder().encode(rows)) == rows)
}

@Test func posterIndexGroupsPinyinAndSkipsTitlePunctuation() {
  let clips = ["转生", "【我推的孩子】", "4 个人", "阿宅", "A10", "A2", "…"].map { title in
    Clip.with {
      $0.title = title
      $0.id = title
    }
  }
  let index = PosterIndex(clips)
  #expect(index.keys == ["#", "A", "W", "Z"])
  #expect(index.first["W"] == "【我推的孩子】")
  #expect(index.ids.filter { $0.hasPrefix("A") } == ["A2", "A10"])
  #expect(PosterIndex.offset(y: -4, height: 60, count: 4) == 0)
  #expect(PosterIndex.offset(y: 32, height: 60, count: 4) == 2)
  #expect(PosterIndex.offset(y: 61, height: 60, count: 4) == 3)
  #expect(PosterIndex.offset(y: 0, height: 0, count: 0) == nil)
}

@Test func indexPreviewFollowsTheSelectedLetterAndStaysOnScreen() {
  #expect(PosterIndex.previewOffset(index: 2, count: 5, height: 75, available: 600) == 0)
  #expect(PosterIndex.previewOffset(index: 3, count: 5, height: 75, available: 600) == 15)
  #expect(PosterIndex.previewOffset(index: 0, count: 20, height: 200, available: 200) == -38)
  #expect(PosterIndex.previewOffset(index: 19, count: 20, height: 200, available: 200) == 38)
}

@Test func libraryDirectoryHidesOnlyConfirmedEmptySources() throws {
  let data = Data(
    #"{"libraries":[{"id":"anime","works":192,"files":5166},{"id":"tv","files":0},{"id":"other","files":7}]}"#
      .utf8)
  let counts = try JSONDecoder().decode(LibraryCounts.self, from: data)
  let sources = ["anime", "tv", "other", "unknown"].map { id in
    Mymedia_V1_Library.with { $0.id = id }
  }
  #expect(counts.visible(sources).map(\.id) == ["anime", "other", "unknown"])
  #expect(counts.visible([sources[1]]).isEmpty)
  #expect(counts.libraries.first?.caption == "192 部")
  #expect(counts.libraries.last?.caption == "7 个文件")
}

@Test func restoredHomeDropsLibraryDirectoryWithoutChangingOtherRows() throws {
  var recent = HomeRow(.recent)
  recent.enabled = false
  let saved = try JSONEncoder().encode([HomeRow(.legacyLibraries), recent, HomeRow(.featured)])
  let rows = HomeRow.restore(saved)
  #expect(!rows.contains { $0.id == .legacyLibraries })
  #expect(rows.first == recent)
  #expect(!rows.contains { $0.id == .featured })
}

@Test func homeNeverStacksOfflineContentOnTheCarousel() {
  #expect(!HomeSource.initial.showsShelves)
  #expect(!HomeSource.offline.showsShelves)
  #expect(HomeSource.partial.showsShelves)
  #expect(HomeSource.online.showsShelves)
  let page = [Clip()]
  #expect(HomeSource.resolved(page: page, shelfFailed: false, directoryLoaded: false) == .partial)
  #expect(HomeSource.resolved(page: page, shelfFailed: true, directoryLoaded: true) == .partial)
  #expect(HomeSource.resolved(page: nil, shelfFailed: false, directoryLoaded: true) == .partial)
  #expect(HomeSource.resolved(page: nil, shelfFailed: true, directoryLoaded: false) == .offline)
  #expect(HomeSource.resolved(page: [], shelfFailed: true, directoryLoaded: false) == .offline)
  #expect(HomeSource.resolved(page: [], shelfFailed: false, directoryLoaded: true) == .online)
}

@Test func homeArtworkReservesOnlyTheGradientAboveTheNormalImage() {
  for height: CGFloat in [320, 375, 420, 440] {
    #expect(HomeArtwork.height(in: height) <= height - 60)
  }
  #expect(HomeArtwork.height(in: 912, expanded: false) == 456)
  let height = HomeArtwork.height(in: 800)
  let extra = HomeArtwork.extra(height: height)
  #expect(abs(height - extra - HomeArtwork.height(in: 800, expanded: false)) < 0.01)
  #expect(HomeArtwork.extra(height: HomeArtwork.height(in: 1200)) == 120)
  #expect(HomeArtwork.blend(extra: extra, top: 50, reduced: false) == 1)
  #expect(HomeArtwork.blend(extra: extra, top: -extra / 2, reduced: false) == 0.5)
  #expect(HomeArtwork.blend(extra: extra, top: -extra, reduced: false) == 0)
  #expect(HomeArtwork.blend(extra: extra, top: -extra, reduced: true) == 1)
  #expect(HomeArtwork.blend(extra: 0, top: 0, reduced: false) == 0)
}

@Test func carouselSlidesBothPagesTogetherAcrossTheLoopBoundary() {
  let width: CGFloat = 402
  for page in [-1, 0, 4, 5] {
    for drag in [CGFloat.zero, -width / 2, -width] {
      let current = HomeArtwork.slideOffset(slot: page, page: page, width: width, drag: drag)
      let next = HomeArtwork.slideOffset(slot: page + 1, page: page, width: width, drag: drag)
      #expect(current == drag)
      #expect(next == current + width)
    }
    #expect(HomeArtwork.slideOffset(slot: page, page: page + 1, width: width, drag: 0) == -width)
    #expect(HomeArtwork.slideOffset(slot: page + 1, page: page + 1, width: width, drag: 0) == 0)
  }
}

@Test func homeCarouselWrapsInBothDirectionsAndHandlesShrinkingShelves() {
  #expect(HomeArtwork.index(-1, count: 5) == 4)
  #expect(HomeArtwork.index(5, count: 5) == 0)
  #expect(HomeArtwork.index(4, count: 3) == 1)
  #expect(HomeArtwork.index(-1, count: 1) == 0)
  #expect(HomeArtwork.index(0, count: 0) == 0)
}

@Test func homeVisibilityAndReorderingSurviveReload() throws {
  var rows = HomeRow.standard
  let index = try #require(rows.firstIndex { $0.id == .pinned })
  rows.move(fromOffsets: [index], toOffset: 0)
  rows[0].enabled = false
  let library = try #require(rows.firstIndex { $0.id == .libraryCards })
  #expect(rows[library].title == "媒体库")
  #expect(!rows[library].hasLimit)
  #expect(rows[0].title == "播放列表")
  rows[library].enabled = false
  let restored = HomeRow.restore(try JSONEncoder().encode(rows))
  #expect(restored == rows)
  #expect(restored.first?.id == .pinned)
  #expect(!restored.filter(\.enabled).contains { $0.id == .pinned })
}

@Test func visibleFavoritesExcludeCharactersWithoutDeletingThem() {
  var data = ShelfData()
  data.favorites = ["work", "character", "person"].map { kind in
    Favorite.with { $0.kind = kind }
  }
  #expect(data.visibleFavorites.map(\.kind) == ["work", "person"])
  #expect(data.favorites.count == 3)
}

@Test func carouselAlwaysPrecedesEditableShelves() throws {
  var banner = HomeRow(.featured)
  banner.enabled = false
  banner.limit = 1
  let library = HomeRow(.libraryCards)
  let recent = HomeRow(.recent)
  let saved = try JSONEncoder().encode([library, banner, recent])
  let editable = HomeRow.restore(saved)
  #expect(!HomeRow.standard.contains { $0.id == .featured })
  #expect(Array(HomeRow.displayed(editable).prefix(3)) == [HomeRow(.featured), library, recent])
  #expect(HomeRow.displayed([recent, banner, library]) == [HomeRow(.featured), recent, library])
  #expect(HomeRow.displayed([]) == [HomeRow(.featured)])
}

@Test func playlistOrderControlsRespectEdgesAndPreserveCover() {
  var list = Playlist.new(["a", "b", "c"])
  list.coverID = "a"
  list.shift("a", by: -1)
  list.shift("c", by: 1)
  list.shift("missing", by: 1)
  #expect(list.items == ["a", "b", "c"])
  list.shift("b", by: -1)
  list.shift("a", by: 1)
  #expect(list.items == ["b", "c", "a"])
  #expect(list.coverID == "a")
}

@Test func unwatchedReplacesSmartShelfInPlace() throws {
  var saved = HomeRow(.legacySmart)
  saved.enabled = false
  saved.limit = 1
  let rows = HomeRow.restore(try JSONEncoder().encode([HomeRow(.next), saved]))
  #expect(rows[1].id == .unwatched && rows[1].title == "未观看")
  #expect(!rows[1].enabled && rows.filter { $0.id == .unwatched }.count == 1)
  let data = ShelfData.with { $0.unwatched = ["a", "b"] }
  #expect(rows[1].episodeEntry == .exact)
  #expect(rows[1].items(data) == ["a"])
  #expect(rows[1].items(data, expanded: true) == ["a", "b"])
}

@Test func searchShowsOnePosterPerWorkAcrossLibraries() {
  let query = CatalogQuery.workSearch("你好", library: MediaRoute.home.searchLibrary)
  let request = query.request(after: "next")
  #expect(request.allLibraries && request.libraryID.isEmpty)
  #expect(request.query == "你好" && request.searchGroup == "work")
  #expect(request.filter.isEmpty && request.criteria.isEmpty && request.after == "next")
  let clips = ["a", "a", "b"].map { key in Clip.with { $0.workKey = key } }
  #expect(query.wallItems(clips, kind: "movie").map(\.workKey) == ["a", "b"])
}

@Test func librarySearchKeepsCurrentScopeWhenSwitchingLibraries() {
  for id in ["anime", "movies"] {
    let query = CatalogQuery.workSearch("你好", library: MediaRoute.collection(id).searchLibrary)
    let request = query.request(after: "")
    #expect(!request.allLibraries && request.libraryID == id)
    #expect(request.searchGroup == "work")
  }
}

@Test func continuingGridUsesWideCardsRegardlessOfPosterPreferences() throws {
  let row = HomeRow(.continuing)
  for width: Int? in [nil, 100, 220] {
    let columns = row.gridColumns(spacing: 16, themeWidth: width, compact: true)
    #expect(columns.count == 1)
    let column = try #require(columns.first)
    guard case .adaptive(let minimum, _) = column.size else {
      Issue.record("Continue watching should adapt to the available width")
      return
    }
    #expect(minimum == 300)
    #expect(column.spacing == 16 && column.alignment == .top)
  }
  let recent = HomeRow(.recent).gridColumns(spacing: 16, themeWidth: nil, compact: true)
  #expect(recent.count == 3)
}
