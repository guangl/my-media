import Foundation
import MyMediaAPI
import SwiftData
import SwiftUI
import Testing

@testable import MyMediaKit

@Test func catalogOrderRoundTrip() throws {
  var rules = CatalogRules()
  rules["hdr"] = "yes"
  rules["resolution"] = "4k"
  for (field, _) in CatalogRules.fields {
    rules.sortField = field
    #expect(rules.sortField == field)
    #expect(rules.ascending == ["pinyin", "original", "path"].contains(field))
    for ascending in [true, false] {
      rules.ascending = ascending
      let data = try JSONEncoder().encode(rules)
      let saved = try JSONDecoder().decode(CatalogRules.self, from: data)
      let query = CatalogQuery(library: "film", search: "", filter: "", rules: saved)
      let page = query.request(after: "cursor")
      #expect(page.sort == field + (ascending ? "_asc" : "_desc"))
      #expect(page.after == "cursor")
      #expect(page.criteria.map(\.key) == ["hdr", "resolution"])
    }
  }
  for field in ["random", ""] {
    rules.sortField = field
    rules.ascending = true
    #expect(rules.order == field)
  }
}

@Test func shuffleSurvivesBackNavigation() {
  var pages = CatalogPages()
  var query = CatalogQuery(library: "movie", search: "", filter: "")
  query.rules.order = "random"
  let seed = pages.request(query).after
  #expect(seed.hasPrefix("random-") && seed.count == 24 && seed.hasSuffix(":"))
  var page = Mymedia_V1_CatalogResponse()
  page.next = seed + "00000000-0000-0000-0000-000000000001"
  pages.receive(page)
  pages.move(back: false)
  #expect(pages.request(query).after == page.next)
  pages.move(back: true)
  #expect(pages.request(query).after == seed)
  query.rules.order = ""
  #expect(pages.request(query).after.isEmpty)
}

#if os(macOS)
  @MainActor @Test func restoreCatalogPanel() async throws {
    let sorted = CatalogRules(order: "last_watch_desc")
    #expect(FilterPanel(sorted) == .viewing)
    let tags = CatalogRules(values: ["audio": "aac", "mandarin": "yes"])
    #expect(FilterPanel(tags) == .tracks)
    let invalid = CatalogRules(values: ["country": "中国", "year": "202", "hdr": "yes"])
    #expect(FilterPanel(invalid) == .metadata)
    for rules in [sorted, tags, invalid] {
      try await render(CatalogFilters(lists: .constant(LibraryLists(current: rules))))
    }
    let shuffle = CatalogRules(order: "random")
    try await render(CatalogSelection(rules: .constant(shuffle), sortedByGroup: false) {})
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_LIBRARY"] != nil))
  @MainActor func filteredCatalogStates() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let library = try #require(env["MYMEDIA_LIBRARY"])
    let client = PlaybackClient(address: address)
    let key = PosterLayout.key(address, library: library)
    let original = UserDefaults.standard.data(forKey: key)
    defer { UserDefaults.standard.set(original, forKey: key) }
    var layout = PosterLayout()
    layout.fields = Set(PosterField.allCases)
    layout.write(key)
    var query = CatalogQuery(library: library, search: "", filter: "")
    query.rules = CatalogRules(values: ["resolution": "sd"], order: "random")
    let first = CatalogPages().request(query)
    let rows = try await SystemRPC(address).catalog(request: first).items
    #expect(!rows.isEmpty)
    try await render(CatalogBrowser(client: client, kind: "series", query: query, smartList: true))
    query.rules["resolution"] = "4k"
    let empty = try await SystemRPC(address).catalog(
      request: CatalogPages().request(query)
    ).items
    #expect(empty.isEmpty)
    try await render(CatalogBrowser(client: client, kind: "series", query: query))
    try await render(
      CatalogBrowser(
        client: PlaybackClient(address: "file:///offline"), kind: "series", query: query))
  }
#endif

@Test func phoneCatalogUsesSelectedOrderAndPreservesFilters() {
  for order in ["", "added_desc", "random", "last_watch_asc", "pinyin_asc", "pinyin_desc"] {
    let saved = CatalogRules(values: ["watch": "new"], order: order, state: "ready")
    for kind in ["anime", "series", "movie"] {
      let query = CatalogQuery.libraryWall("library", kind: kind, rules: saved)
      let request = query.request(after: "cursor")
      let sort = order.isEmpty ? "added_desc" : order
      #expect(request.searchGroup == (kind != "movie" && sort == "added_desc" ? "work" : ""))
      #expect(request.sort == sort && request.after == "cursor")
      #expect(query.orderPostersByTitle == (order.isEmpty || order == "pinyin_asc"))
      if kind != "movie" {
        #expect(
          request
            == CatalogQuery.desktopLibrary("library", kind: kind, rules: saved).request(
              after: "cursor"))
      }
      #expect(request.filter == "ready")
      #expect(query.rules["watch"] == "new")
    }
    #expect(saved.order == order)
  }
}

@Test func personalLibraryKeepsLatestSessionPerItem() {
  let rows = ["a", "", "b", "a", "c", "d"].enumerated().map { index, id in
    var row = Mymedia_V1_Viewing()
    row.itemID = id
    row.session = String(index)
    return row
  }
  #expect(recentRecords(rows).map(\.session) == ["0", "2", "4"])
  #expect(historyTime(754) == "12:34")
  #expect(historyTime(3601) == "01:00:01")
}

@Test func compactPosterWallUsesThreeTopAlignedColumns() {
  let layout = PosterLayout()
  let columns = layout.columns(grid: true, compact: true)
  #expect(columns.count == 3)
  #expect(columns.allSatisfy { $0.alignment == .top && $0.spacing == 16 })
  #expect(abs(114 / PosterLayout.aspect - 171) < 0.001)
  #expect(layout.columns(grid: true, themeWidth: 220, compact: true).count == 1)
  #expect(layout.columns(grid: false, compact: true).count == 1)
  let custom = PosterLayout(count: 4).columns(grid: true, compact: true)
  #expect(custom.count == 4)
  #expect(custom.allSatisfy { $0.alignment == .top })
  #expect(layout.columns(grid: true).first?.alignment == .top)
}

@Test func favoritesAndFullCreditsKeepThreePhoneColumnsAtEveryPosterSize() {
  for width: Int? in [nil, 100, 128, 145, 150, 220] {
    let columns = PosterLayout.favoriteColumns(compact: true, spacing: 16, minimumWidth: width)
    #expect(columns.count == 3)
    #expect(columns.allSatisfy { $0.alignment == .top && $0.spacing == 16 })
  }
  let desktop = PosterLayout.favoriteColumns(compact: false, spacing: 16, minimumWidth: 145)
  guard case .adaptive(let minimum, _) = desktop.first?.size else {
    Issue.record("Wide filmographies should adapt to the window")
    return
  }
  #expect(minimum == 145)
}

@Test func desktopAndPhoneShareWorkWallAndKeepEpisodeSearch() {
  let query = CatalogQuery.desktopLibrary("anime", kind: "anime", rules: CatalogRules())
  let wall = CatalogQuery.libraryWall("anime", kind: "anime", rules: CatalogRules())
  #expect(query.request(after: "") == wall.request(after: ""))
  #expect(wall.orderPostersByTitle)
  #expect(CatalogQuery.workSearch("海", library: nil).orderPostersByTitle)
  var first = Clip()
  first.id = "1"
  first.workKey = "series"
  var other = first
  other.id = "2"
  var remake = first
  remake.id = "3"
  remake.workKey = "another-year"
  let items = [first, other, remake]
  let custom = CatalogQuery.desktopLibrary(
    "anime", kind: "anime", rules: CatalogRules(order: "random"))
  #expect(custom.request(after: "").sort == "random")
  #expect(custom.wallItems(items, kind: "anime").map(\.id) == ["1", "3"])
  let search = CatalogQuery(library: "anime", search: "test", filter: "", group: "episode")
  #expect(search.wallItems(items, kind: "anime").count == 3)
}

@Test func wallSummaryRequestSurvivesPageAppendsAndRetriesOnlyFailures() {
  var queue = WallSummaryQueue()
  let items = (0..<105).map { index -> Clip in
    var item = Clip()
    item.id = String(index)
    return item
  }
  #expect(queue.waitingForFirstBatch)
  let first = queue.pending(Array(items.prefix(50)))
  #expect(first.count == 50)
  #expect(queue.pending(items) == first)
  queue.finish(first, success: true)
  #expect(!queue.waitingForFirstBatch)
  let second = queue.pending(items)
  #expect(second.first == "50")
  queue.finish(second, success: false)
  let last = queue.pending(items)
  #expect(last.count == 5)
  queue.finish(last, success: true)
  #expect(queue.pending(items).isEmpty)
  queue.retry()
  #expect(queue.pending(items) == second)
}

@Test @MainActor func phoneRestoresLibraryPaginationAndIndexOrderSeparately() {
  let locations = CatalogLocations()
  let query = CatalogQuery.libraryWall("a", kind: "anime", rules: CatalogRules())
  locations.save(query, y: 742, batches: 3, byTitle: true)
  #expect(locations.read(query)?.batches == 3)
  #expect(locations.read(query)?.offset == 742)
  #expect(locations.read(query)?.byTitle == true)
  var sorted = query
  sorted.rules.order = "rating_desc"
  #expect(locations.read(sorted) == nil)
  sorted.rules.order = "random"
  locations.save(sorted, y: 101, batches: 2)
  #expect(locations.read(sorted) == nil)
  locations.save(query, y: 0, batches: 1)
  #expect(locations.read(query) == nil)
}

@Test func phoneSearchSendsOnlyExplicitGlobalFilters() {
  let query = CatalogQuery(
    library: "a", search: "夜樱", filter: "", allLibraries: true,
    group: "work", rules: CatalogRules(values: ["year": "2024"], order: "rating_desc"),
    globalCriteria: true)
  let request = query.request(after: "next")
  #expect(request.libraryID.isEmpty && request.sort.isEmpty && request.filter.isEmpty)
  #expect(request.criteria.first?.value == "2024" && request.after == "next")
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_LIBRARY"] != nil))
@MainActor func sidebarAndFeaturedPreviewsMatchCatalog() async throws {
  let env = ProcessInfo.processInfo.environment
  let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
  let library = try #require(env["MYMEDIA_LIBRARY"])
  let api = try SystemRPC(address)
  let libraries = try await api.listLibraries(request: .init()).libraries
  let source = try #require(libraries.first { $0.id == library })
  let previews = CatalogPreviewStore()
  await previews.prepareSidebar([source], address: address)
  let rules = LibraryLists.read(LibraryLists.key(address, library)).current
  let query = CatalogQuery.desktopLibrary(library, kind: source.kind, rules: rules)
  let page = try #require(previews.read(endpoint: address, query: query))
  #expect(page.items.allSatisfy { $0.libraryID == library })
  let rows = try await api.catalog(request: .with { $0.libraryID = library }).items
  let clip = try #require(rows.first { $0.season == "2" })
  let client = PlaybackClient(address: address)
  let cache = RecentEpisodes()
  await cache.prepareFeatured(clip, client: client)
  let preview = cache.read(client, library: library, clip: clip)
  let full = try await EpisodeSection.load(client: client, library: library, clip: clip)
  #expect(preview.contains { $0.id == clip.id })
  #expect(preview.map(\.id) == full.rows.map(\.id))
  #expect(cache.read(client, library: "other", clip: clip).isEmpty)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_LIBRARY"] != nil))
  @MainActor func episodeQueueMatchesSeasonJumpAndKeepsPlayableVersions() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let library = try #require(env["MYMEDIA_LIBRARY"])
    let api = try SystemRPC(client.address)
    let records = try await api.catalog(request: .with { $0.libraryID = library }).items
    let current = try #require(records.first { $0.season == "2" })
    let page = try await EpisodeWindow.fetch(
      client, library: library, clip: current, anchor: current.id)
    let first = try #require(page.episodeSeasons.first { $0.season == "1" })
    let jump = try await EpisodeWindow.fetch(
      client, library: library, clip: current, anchor: first.firstID)
    #expect(jump.items.map(\.id) == page.items.map(\.id))
    #expect(jump.items.contains { $0.id == current.id })
    let player = PlayerScreen(
      client: client, clip: current, episodes: jump.items, mode: "auto", paged: true)
    let queue = player.queue
    #expect(queue.filter { $0.season == "1" }.count == Int(first.count))
    #expect(queue.last?.id == current.id)
    #expect(player.neighbor(-1)?.season == "1")
    try await render(
      PlaybackQueueView(client: client, rows: queue, current: current.id, source: current) { _ in })
    try await render(
      DownloadSelection(clip: current, episodes: [current], client: client, scope: .series) { _ in }
    )
    try await render(player)
  }
#endif

@Test func finaleLoadsBothPagesBeforeScrollingBackFromEpisode24() async throws {
  let rows = (1...24).map { number in
    Clip.with {
      $0.id = UUID().uuidString
      $0.season = "2"
      $0.episode = String(number)
    }
  }
  var page = EpisodeWindow.Page()
  page.items = Array(rows.suffix(5))
  page.episodeRecent = rows[23].id
  page.episodePrevious = "start:" + rows[7].id
  page.episodeSeasons = [
    .with {
      $0.season = rows[23].season
      $0.firstID = rows[0].id
      $0.count = 24
    }
  ]
  var first = page
  first.items = Array(rows.prefix(12))
  first.episodePrevious = "start:previous-season"
  first.episodeFollowing = "start:" + rows[12].id
  var second = page
  second.items = Array(rows.suffix(12))
  second.episodeFollowing = "start:next-season"
  var requests: [String] = []
  let full = try await EpisodeWindow.filledSeason(page, anchor: "recent") { anchor in
    requests.append(anchor)
    return requests.count == 1 ? first : second
  }
  #expect(requests == ["start:" + rows[0].id, first.episodeFollowing])
  #expect(full.items == rows)
  #expect(full.episodeRecent == rows[23].id)
  #expect(full.episodePrevious == first.episodePrevious)
  #expect(full.episodeFollowing == second.episodeFollowing)
  var window = EpisodeWindow()
  window.replace(full)
  #expect(window.prefetch(rows[19].id, in: full.items).isEmpty)
  second.items.removeLast()
  let incomplete = try await EpisodeWindow.filledSeason(page, anchor: rows[23].id) {
    $0 == first.episodeFollowing ? second : first
  }
  #expect(incomplete == page)
}
