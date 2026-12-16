import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

@Test func catalogLabelsReflectActiveOrderAndRestoreSortAfterSearch() {
  var rules = CatalogRules()
  #expect(rules.orderTitle == "默认排序")
  rules.sortField = "random"
  #expect(rules.orderTitle == "随机")
  rules.sortField = "added"
  #expect(rules.orderTitle == "最近添加")
  rules.ascending = true
  #expect(rules.orderTitle == "入库时间")
  rules.state = "review"
  var query = CatalogQuery(
    library: "series", search: "日出", filter: rules.state, group: "episode", rules: rules)
  let grouped = query.request(after: "")
  #expect(grouped.searchGroup == "episode")
  #expect(grouped.filter == "review")
  #expect(grouped.sort.isEmpty)
  query.group = ""
  #expect(query.request(after: "").sort == "added_asc")
}

@Test func historyRemovalOnlyTargetsSelectedSessions() throws {
  var selection = HistorySelection()
  #expect(selection.removal == nil)
  selection.toggle("b")
  selection.toggle("a")
  let request = try #require(selection.removal)
  #expect(request.action == "remove")
  #expect(request.sessions == ["a", "b"])
  selection.toggle("a")
  #expect(selection.removal?.sessions == ["b"])
  for index in 1...99 { selection.toggle(String(index)) }
  #expect(selection.removal?.sessions.count == 100)
  selection.toggle("overflow")
  #expect(selection.removal == nil)
}

@Test @MainActor func historyRewindsOnceWhileBookmarksPreserveExactLoopBounds() {
  let row = Mymedia_V1_Viewing.with {
    $0.itemID = "episode-4"
    $0.title = "潮汐来信"
    $0.position = 34.5
  }
  let resume = row.resumeMark(back: 10)
  #expect(resume.itemID == row.itemID && resume.title == row.title)
  #expect(resume.start == 24.5)
  #expect(row.resumeMark(back: 90).start == 0)
  #expect(row.resumeMark(back: -1).start == 34.5)
  let mark = VideoMark.with {
    $0.itemID = row.itemID
    $0.start = row.position
    $0.end = 42.5
  }
  let client = PlaybackClient(address: "file:///offline")
  let model = PlayerModel(client: client, downloads: nil)
  model.info = SessionInfo.with { $0.duration = 60 }
  model.seekToBookmark(mark)
  #expect(model.current == 34.5)
  #expect(model.loop.start == 34.5 && model.loop.end == 42.5)
  model.seekToBookmark(resume)
  #expect(model.current == 24.5)
  #expect(model.loop.start == nil && model.loop.end == nil)
}

#if os(macOS)
  @Test @MainActor func embeddedCatalogRendersCardsAndSortingOffline() async throws {
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    let library = UUID().uuidString
    let layoutKey = PosterLayout.key(client.address, library: library)
    defer { UserDefaults.standard.removeObject(forKey: layoutKey) }
    let layout = PosterLayout(fields: [.title, .year, .progress, .technical])
    layout.write(layoutKey)
    let clip = Clip.with {
      $0.libraryID = library
      $0.libraryName = "番剧"
      $0.libraryKind = "series"
      $0.id = "episode"
      $0.title = "潮汐来信"
      $0.episode = "4"
      $0.favorite = true
      $0.progress.position = 61
      $0.progress.duration = 120
      $0.technical = "4K HDR"
      $0.fields = [
        .with {
          $0.key = "summary"
          $0.value = "剧集简介"
        }
      ]
    }
    var pages = CatalogPages()
    pages.receive(.with { $0.items = [clip] })
    let query = CatalogQuery(
      library: library, search: "", filter: "", rules: CatalogRules(order: "added_desc"))
    let browser = CatalogBrowser(
      client: client, kind: "series", query: query, phoneRules: .constant(query.rules),
      pages: pages, layout: layout, loading: false)
    try await render(NavigationStack { browser })
    var style = AppearanceSettings()
    style.layout = "详情"
    let detailStyle = style
    try await render(NavigationStack { browser.environment(\.cinemaStyle, detailStyle) })
  }

  @Test @MainActor func historyAndBookmarkDestinationsRenderWithoutServer() async throws {
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    let row = Mymedia_V1_Viewing.with {
      $0.itemID = UUID().uuidString
      $0.session = UUID().uuidString
      $0.title = "星河"
      $0.startedUnix = 1_700_000_000
      $0.device = "iPhone"
      $0.elapsed = 15
      $0.position = 120
    }
    var selected = HistorySelection()
    selected.toggle(row.session)
    let chosen = selected
    try await render(
      NavigationStack {
        List {
          HistoryRecordRow(client: client, row: row, selection: .constant(chosen))
          HistoryRecordRow(client: client, row: row, selection: .constant(HistorySelection()))
        }
      })
    try await render(HistoryView(client: client, embedded: true))
    try await render(HistoryPlayback(client: client, record: row))
    let mark = VideoMark.with {
      $0.itemID = row.itemID
      $0.id = UUID().uuidString
      $0.title = row.title
      $0.start = 30
      $0.note = "开场"
    }
    let journal = BookmarkJournal.shared
    defer {
      UserDefaults.standard.removeObject(forKey: "MyMedia.bookmarks.cache." + client.address)
    }
    journal.cache([mark], address: client.address, item: "")
    try await render(BookmarkLibrary(client: client, embedded: true))
    #expect(journal.cached(client.address, item: "") == [mark])
    try await render(RecordedPlayback(client: client, mark: mark))
  }
#endif
