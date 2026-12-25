import Foundation
import MyMediaAPI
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
  #expect(!clip.usesJacket)
  clip.provider = "av"
  #expect(clip.usesJacket)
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

@Test @MainActor
func restoredWallRetriesTheWholeChainAndKeepsLibraryOffsetsSeparate() async throws {
  let locations = CatalogLocations()
  let query = CatalogQuery(library: "one", search: "", filter: "")
  locations.save(query, y: 720, batches: 3)
  locations.save(query, y: .nan, batches: 8)
  let saved = try #require(locations.read(query))
  #expect(saved.offset == 720 && saved.batches == 3)
  #expect(locations.read(CatalogQuery(library: "two", search: "", filter: "")) == nil)
  func page(_ id: String, _ next: String) -> Mymedia_V1_CatalogResponse {
    .with {
      $0.items = [Clip.with { $0.id = id }]
      $0.next = next
    }
  }
  var pages = CatalogPages()
  pages.receive(page("cached", "old"))
  do {
    pages = try await pages.restoring(first: page("one", "a"), batches: saved.batches) { cursor in
      if cursor == "b" { throw URLError(.networkConnectionLost) }
      return page("two", "b")
    }
    Issue.record("Published a partial wall")
  } catch let error as URLError {
    #expect(error.code == .networkConnectionLost)
  }
  #expect(pages.items.map(\.id) == ["cached"] && pages.next == "old")
  var cursors: [String] = []
  pages = try await pages.restoring(first: page("one", "a"), batches: saved.batches) { cursor in
    cursors.append(cursor)
    return cursor == "a" ? page("two", "b") : page("three", "a")
  }
  #expect(cursors == ["a", "b"] && pages.next.isEmpty)
  #expect(pages.items.map(\.id) == ["one", "two", "three"])
  let shorter = try await pages.restoring(first: page("one", ""), batches: saved.batches) { _ in
    Issue.record("Fetched beyond the end of a shorter library")
    return page("unexpected", "")
  }
  #expect(shorter.batchCount == 1 && shorter.items.count == 1)
  locations.save(query, y: 0, batches: 1)
  #expect(locations.read(query) == nil)
}

@Test func displayPayloadUsesMeasuredValuesAndKeepsSearchDetails() {
  let wall = CatalogQuery.libraryWall("tv", kind: "anime", rules: .init())
  #expect(wall.request(after: "next").displayOnly)
  #expect(!CatalogQuery.workSearch("天空", library: "tv").request(after: "").displayOnly)
  var clip = Clip()
  clip.technical = "120 秒 · 720p"
  #expect(clip.episodeDuration == "2 分钟")
  clip.measuredSeconds = 1440
  clip.videoResolution = "1080p"
  #expect(clip.episodeDuration == "24 分钟")
  #expect(clip.detailMetadata.contains("1080p"))
  clip.thumbnail = "/images/posters/abc-1440-q90-v1.webp"
  #expect(clip.artwork(width: 480) == "/images/posters/abc-480-q82-v1.webp")
  #expect(clip.posterWidth(points: 110, scale: 2) == 240)
  #expect(clip.posterWidth(points: 110, scale: 3) == 480)
  #expect(clip.posterWidth(points: 270, scale: 2) == 960)
  clip.provider = "av"
  #expect(clip.posterWidth(points: 110, scale: 2) == 480)
}

@Test @MainActor func fullDetailCacheRequiresSameServerAndRevision() {
  let cache = DetailFields()
  let now = ContinuousClock.now
  var item = Clip()
  item.id = "one"
  item.revision = "2"
  item.fields = [
    .with {
      $0.key = "episodeSummary"
      $0.value = "简介"
    }
  ]
  cache.save(item, server: "a", now: now)
  item.fields = []
  item.progress.position = 60
  item.favorite = true
  let hit = cache.read(item, server: "a")
  #expect(hit?.summary == "简介")
  #expect(hit?.favorite == true && hit?.progress.position == 60)
  #expect(cache.read(item, server: "b") == nil)
  #expect(cache.read(item, server: "a", now: now.advanced(by: .seconds(46))) == nil)
  item.revision = "3"
  #expect(cache.read(item, server: "a") == nil)
}

@Test func catalogClientBatchesRequestsAndDiscardsCancelledResponses() async throws {
  let client = CatalogClient { request in
    #expect(request.includeProgress && request.skipStats)
    #expect((1...50).contains(request.itemIds.count))
    return .with { page in
      page.items = request.itemIds.map { id in Clip.with { $0.id = id } }
    }
  }
  let ids = (0..<101).map(String.init)
  let rows = try await client.clips(ids)
  #expect(rows.map(\.id) == ids)
  let cancelled = Task {
    let delayed = CatalogClient { _ in
      withUnsafeCurrentTask { $0?.cancel() }
      return .init()
    }
    return try await delayed.fetch(.init())
  }
  await #expect(throws: CancellationError.self) { try await cancelled.value }
}
