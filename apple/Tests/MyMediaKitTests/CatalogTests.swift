import Foundation
import SwiftData
import SwiftUI
import Testing

@testable import MyMediaKit

@Test @MainActor func cursorMatchesBinaryOrder() throws {
  let config = ModelConfiguration(isStoredInMemoryOnly: true, cloudKitDatabase: .none)
  let store = try ModelContainer(for: LibraryCard.self, configurations: config)
  let context = store.mainContext
  let ids = ["a2", "a10", "a11", "a1", "a3"]
  for id in ids { context.insert(LibraryCard(id: id, title: id)) }
  try context.save()
  var seen: [String] = []
  for _ in ids {
    let rows = try LibraryCard.page(context, after: seen.last ?? "", limit: 0)
    #expect(rows.count == 1)
    seen.append(try #require(rows.first?.stableID))
  }
  #expect(seen == ids.sorted())
  #expect(try LibraryCard.page(context, after: "a3").isEmpty)
}

@Test func continuousCatalogKeepsEarlierPostersAndRejectsStaleResponses() {
  var pages = CatalogPages()
  func batch(_ ids: [String], next: String) -> Mymedia_V1_CatalogResponse {
    var page = Mymedia_V1_CatalogResponse()
    page.items = ids.map { id in Clip.with { $0.id = id } }
    page.next = next
    return page
  }
  pages.receive(batch(["a", "b"], next: "first"))
  pages.append(batch(["b", "c"], next: "second"), after: "first")
  pages.append(batch(["stale"], next: ""), after: "first")
  #expect(pages.items.map(\.id) == ["a", "b", "c"])
  #expect(pages.batchCount == 2 && pages.next == "second")
  pages.append(batch(["d"], next: "first"), after: "second")
  #expect(pages.items.map(\.id) == ["a", "b", "c", "d"])
  #expect(pages.next.isEmpty)
  pages.receive(batch(["e"], next: "first"))
  pages.append(batch(["f"], next: ""), after: "first")
  #expect(pages.items.map(\.id) == ["e", "f"])
  #expect(pages.batchCount == 2 && pages.next.isEmpty)
}

@Test func browsePagesKeepOnlyCurrentItems() {
  var pages = CatalogPages()
  pages.move(back: true)
  pages.move(back: false)
  #expect(pages.number == 1)
  var page = Mymedia_V1_CatalogResponse()
  for index in 1...3 {
    var clip = Clip()
    clip.id = String(index)
    page.items = [clip]
    page.next = index == 3 ? "" : clip.id
    pages.receive(page)
    #expect(pages.items == [clip])
    pages.move(back: false)
    if index < 3 {
      #expect(pages.items.isEmpty)
      #expect(pages.cursor == clip.id)
    }
  }
  #expect(pages.number == 3)
  #expect(pages.items.first?.id == "3")
  pages.move(back: true)
  #expect(pages.cursor == "1")
  #expect(pages.next.isEmpty)
  pages.move(back: true)
  #expect(pages.cursor.isEmpty)
}

@Test func queryScopesCursors() {
  let query = CatalogQuery(library: "movie", search: "天空", filter: "ready")
  let request = query.request(after: "cursor")
  #expect(request.skipStats)
  #expect(request.libraryID == "movie")
  #expect(request.query == "天空")
  #expect(request.filter == "ready")
  #expect(request.after == "cursor")
  #expect(query != CatalogQuery(library: "tv", search: "天空", filter: "ready"))
  #expect(query != CatalogQuery(library: "movie", search: "", filter: "ready"))
  #expect(query != CatalogQuery(library: "movie", search: "天空", filter: ""))
}

@Test func posterVariantsPreserveVersionAndFallback() {
  var clip = Clip()
  clip.thumbnail = "/images/catalog/frame.webp"
  #expect(clip.artwork(width: 240) == clip.thumbnail)
  clip.thumbnail = "/images/posters/abc-480-q82-v1.webp"
  #expect(clip.hasPoster)
  #expect(clip.artwork(width: 240) == "/images/posters/abc-240-q82-v1.webp")
  #expect(clip.artwork(width: 960) == "/images/posters/abc-960-q82-v1.webp")
  clip.thumbnail = "/images/posters/def-480-q82-v1.webp"
  #expect(clip.artwork(width: 240) == "/images/posters/def-240-q82-v1.webp")
}

@Test func globalSearchRoutesResultsToTheirLibrary() {
  let query = CatalogQuery(
    library: "current", search: "花泽香菜", filter: "ready",
    allLibraries: true, group: "person")
  let request = query.request(after: "rank:last")
  #expect(request.libraryID.isEmpty && request.allLibraries)
  #expect(request.searchGroup == "person" && request.after == "rank:last")
  var clip = Clip()
  var field = Mymedia_V1_FieldValue()
  field.key = "voices"
  field.value = "花泽香菜"
  clip.fields = [field]
  #expect(clip.matchDetails("person") == "声优 · 花泽香菜")
  #expect(clip.matchDetails("character").isEmpty)
  field.key = "characters"
  field.value = "千寻"
  clip.fields = [field]
  #expect(clip.matchDetails("character") == "角色 · 千寻")
  #expect(clip.matchDetails("").isEmpty)
}

@Test func historyIsBoundedAndScopedToTheServer() throws {
  let suite = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: suite))
  defer { storage.removePersistentDomain(forName: suite) }
  let history = RecentSearches(address: "one", storage: storage)
  let other = RecentSearches(address: "two", storage: storage)
  for index in 0..<25 { history.remember("word\(index)") }
  history.remember("  WORD9 ")
  history.remember("  ")
  #expect(history.values.count == 20)
  #expect(history.values.first == "WORD9")
  #expect(!history.values.contains("word9"))
  #expect(other.values.isEmpty)
  other.remember("星河")
  history.clear()
  #expect(history.values.isEmpty && other.values == ["星河"])
}

@Test func libraryRulesPersistAndStayScoped() throws {
  let suite = UUID().uuidString
  let store = try #require(UserDefaults(suiteName: suite))
  defer { store.removePersistentDomain(forName: suite) }
  let key = LibraryLists.key("server", "animation")
  var rules = CatalogRules()
  rules["year"] = "今年"
  #expect(!rules.valid)
  rules["year"] = ""
  rules["minRating"] = "8"
  rules["maxRating"] = "5"
  #expect(!rules.valid)
  rules["maxRating"] = ""
  rules["watch"] = "new"
  rules["status"] = "ended"
  rules.order = "path_desc"
  #expect(rules.valid)
  let lists = LibraryLists(current: rules, saved: ["高分未看": rules])
  lists.write(key, to: store)
  #expect(LibraryLists.read(key, from: store) == lists)
  #expect(LibraryLists.read(LibraryLists.key("server", "movie"), from: store) == LibraryLists())
  #expect(LibraryLists.read(LibraryLists.key("other", "animation"), from: store) == LibraryLists())
  var query = CatalogQuery(library: "animation", search: "故事", filter: "", rules: rules)
  let page = query.request(after: "a")
  #expect(page.criteria.map(\.key) == ["minRating", "status", "watch"])
  #expect(page.sort == "path_desc")
  query.group = "work"
  #expect(query.request(after: "").sort.isEmpty)
  query.allLibraries = true
  #expect(query.request(after: "").criteria.isEmpty)
}

@Test @MainActor func smartListRetriesAndStopsOnCancellation() async {
  var calls = 0
  await refreshSmartList(every: .milliseconds(1)) {
    calls += 1
    if calls == 1 { throw URLError(.networkConnectionLost) }
    throw CancellationError()
  }
  #expect(calls == 2)
  let task = Task { @MainActor in
    await refreshSmartList { calls += 1 }
  }
  task.cancel()
  await task.value
  #expect(calls == 2)
}

@Test @MainActor func seasonSectionsKeepVersionsAndRestartOnlyOnRequest() {
  var clip = Clip()
  clip.season = "2"
  clip.episode = "3"
  clip.fields = [
    .with {
      $0.key = "episodeTitle"
      $0.value = " 返航 "
    }
  ]
  #expect(clip.episodeLabel == "第 3 集 · 返航")
  var later = clip
  later.season = "10"
  var alternate = clip
  alternate.path = "alternate"
  let groups = EpisodeSection.group([later, clip, alternate])
  #expect(groups.map(\.id) == ["2", "10"])
  #expect(groups.first?.items == [clip, alternate])
  #expect(PlayerModel.startPosition(83, back: 10, fromStart: true) == 0)
  #expect(PlayerModel.startPosition(83, back: 10, fromStart: false) == 73)
  #expect(PlayerModel.startPosition(3, back: 10, fromStart: false) == 0)
}

@Test @MainActor func posterProgressHandlesUnknownDurationAndSharedVersions() {
  var item = Clip()
  #expect(ClipProgress(item: item).label == "未看")
  item.progress.position = 15
  #expect(ClipProgress(item: item).fraction == nil)
  #expect(ClipProgress(item: item).label == "看到 0:00:15")
  item.progress.duration = 30
  #expect(ClipProgress(item: item).fraction == 0.5)
  item.progress.duration = 12
  #expect(ClipProgress(item: item).fraction == 1)
  item.progress.position = 0
  item.progress.watched = true
  #expect(ClipProgress(item: item).label == "已看")
  #expect(ClipProgress(item: item).fraction == 1)
  let query = CatalogQuery(library: "a", search: "", filter: "")
  #expect(query.request(after: "a").includeProgress)
}

@Test @MainActor func posterSettingsStayLocalToLibrary() throws {
  let suite = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: suite))
  defer { storage.removePersistentDomain(forName: suite) }
  let key = PosterLayout.key("a", library: "movie")
  var layout = PosterLayout()
  #expect(layout.columns(grid: true).count == 1)
  layout.count = 3
  layout.above = true
  layout.set(.year, enabled: true)
  layout.set(.title, enabled: false)
  layout.write(key, to: storage)
  let saved = PosterLayout.read(key, from: storage)
  #expect(saved == layout)
  #expect(saved.columns(grid: true).count == 3)
  #expect(saved.columns(grid: false).count == 1)
  let other = PosterLayout.key("a", library: "tv")
  #expect(PosterLayout.read(other, from: storage) == PosterLayout())
  var item = Clip()
  item.title = "电影"
  item.provider = "tmdb"
  item.technical = "HD"
  for (key, value) in [
    ("country", "中国"), ("date", "2024-09-10"), ("rating", "8.6"), ("original", "Movie"),
    ("genres", "动画"),
    ("status", "Ended"),
  ] {
    item.fields.append(
      .with {
        $0.key = key
        $0.value = value
      })
  }
  let region = PosterLayout(fields: [.title, .country, .year])
  #expect(region.details(item) == "2024 · 中国")
  #expect(region.details(Clip()).isEmpty)
  #expect(
    PosterField.allCases.map { $0.text(item) } == [
      "电影", "Movie", "2024", "中国", "动画", "TMDB 8.6", "Ended", "未看", "", "HD",
    ])
}

@Test func watchHistoryUsesLocalDaysIncludingClockChanges() throws {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = try #require(TimeZone(identifier: "America/Los_Angeles"))
  var filter = HistoryDay()
  #expect(filter.bounds(calendar: calendar) == nil)
  filter.enabled = true
  filter.date = try #require(
    calendar.date(from: DateComponents(year: 2026, month: 3, day: 8, hour: 13)))
  let spring = try #require(filter.bounds(calendar: calendar))
  #expect(spring.duration == 23 * 3600)
  filter.date = try #require(
    calendar.date(from: DateComponents(year: 2026, month: 11, day: 1, hour: 13)))
  let fall = try #require(filter.bounds(calendar: calendar))
  #expect(fall.duration == 25 * 3600)
  #expect(HistoryDay.time(0, fallback: "2026-01-01 12:34:56+00") == "2026-01-01 12:34:56")
}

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
    let rows = try await StatusClient.client(address).catalog(request: first).result.get().items
    #expect(!rows.isEmpty)
    try await render(CatalogBrowser(client: client, kind: "series", query: query, smartList: true))
    query.rules["resolution"] = "4k"
    let empty = try await StatusClient.client(address).catalog(
      request: CatalogPages().request(query)
    ).result.get().items
    #expect(empty.isEmpty)
    try await render(CatalogBrowser(client: client, kind: "series", query: query))
    try await render(
      CatalogBrowser(
        client: PlaybackClient(address: "file:///offline"), kind: "series", query: query))
  }
#endif

@Test func phoneCatalogIgnoresLegacyOrderAndPreservesFilters() {
  for order in ["", "random", "last_watch_asc"] {
    let saved = CatalogRules(values: ["watch": "new"], order: order, state: "ready")
    for kind in ["anime", "series", "movie"] {
      let query = CatalogQuery.libraryWall("library", kind: kind, rules: saved)
      let request = query.request(after: "cursor")
      #expect(request.searchGroup == (kind == "movie" ? "" : "work"))
      #expect(request.sort == "added_desc" && request.after == "cursor")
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

@Test func desktopAndPhoneShareWorkWallAndKeepEpisodeSearch() {
  let query = CatalogQuery.desktopLibrary("anime", kind: "anime", rules: CatalogRules())
  #expect(query == CatalogQuery.libraryWall("anime", kind: "anime", rules: CatalogRules()))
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
