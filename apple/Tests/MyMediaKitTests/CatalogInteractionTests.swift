import Foundation
import SwiftData
import SwiftUI
import Testing

@testable import MyMediaKit

@Test func smartListAppliesOnlyValidUniqueNamesAndRestoresByName() {
  let recent = CatalogRules(order: "added_desc")
  let watched = CatalogRules(values: ["watch": "watched"], order: "last_watch_desc")
  var lists = LibraryLists()
  let saved = lists.apply(recent, title: "最近")
  #expect(saved && lists.current == recent)
  let duplicate = lists.apply(watched, title: "最近")
  #expect(!duplicate && lists.current == recent)
  let invalid = lists.apply(CatalogRules(values: ["year": "20"]), title: "错误")
  #expect(!invalid && lists.saved == ["最近": recent])
  let applied = lists.apply(watched, title: "")
  #expect(applied && lists.current == watched && lists.saved.count == 1)
  let missing = lists.select("不存在")
  #expect(!missing && lists.current == watched)
  let restored = lists.select("最近")
  #expect(restored && lists.current == recent)
}

@Test @MainActor func legacyLayoutKeepsSyncPreferenceAndSearchHistoryScoped() throws {
  let domain = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: domain))
  defer { storage.removePersistentDomain(forName: domain) }
  let theme = ThemeStore("home", storage: storage)
  var settings = AppearanceSettings()
  settings.radius = 16
  theme.save(settings, enabled: true)
  settings.layout = "列表"
  theme.save(settings, enabled: true)
  let restored = ThemeStore("home", storage: storage)
  #expect(restored.enabled && restored.settings.layout == "列表" && restored.settings.radius == 16)
  settings.layout = "invalid"
  restored.save(settings, enabled: true)
  #expect(restored.settings.layout == "列表")
  let recent = RecentSearches(address: "home", storage: storage)
  #expect(recent.remember(" 天空 ") == ["天空"])
  #expect(recent.remember("") == ["天空"])
  #expect(recent.clear().isEmpty && recent.values.isEmpty)
}

@Test func mirrorReadsLongSeriesAcrossPagesAndRejectsDuplicateBatch() async throws {
  let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let mirror = try LibraryMirror(directory: directory)
  let server = "http://localhost"
  let episodes = (1...101).map { number in
    Clip.with {
      $0.id = String(number)
      $0.series = "长篇"
      $0.workKey = "work"
      $0.libraryID = "series"
      $0.episode = String(number)
    }
  }
  for index in stride(from: 0, to: episodes.count, by: 50) {
    let batch = LibraryDelta.with {
      $0.items = Array(episodes.dropFirst(index).prefix(50))
      $0.cursor = String(index)
    }
    try await mirror.apply(batch, server: server, limit: 1 << 20)
  }
  let rows = try await mirror.episodes(server, relativeTo: episodes[0])
  #expect(Set(rows.map(\.id)) == Set(episodes.map(\.id)))
  let invalid = LibraryDelta.with {
    $0.items = [episodes[0], episodes[0]]
    $0.cursor = "bad"
  }
  await #expect(throws: URLError.self) {
    try await mirror.apply(invalid, server: server, limit: 1 << 20)
  }
  let status = try await mirror.status(server)
  #expect(status.count == 101 && status.cursor == "100")
}

#if os(macOS)
  @Test @MainActor func libraryOptionsUseIsolatedStoresAndHandleMissingStorage() async throws {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    let mirror = try LibraryMirror(directory: root.appending(path: "catalog"))
    let downloads = try DownloadStore(directory: root.appending(path: "video"))
    let panels: [LibraryPanel] = [.cached(mirror), .downloads(downloads)]
    #expect(Set(panels.map(\.id)).count == panels.count)
    for panel in panels { try await render(panel.content(client)) }
    try await render(
      VStack {
        EmptyLibrary(client: client)
        LibraryPanel.cached(nil).content(client)
        LibraryPanel.downloads(nil).content(client)
        SearchSuggestions(terms: ["星河", "星辰"]) {}
      })
    try await render(HistoryView(client: client, day: HistoryDay(enabled: true)))
  }

  @Test @MainActor func scopedSearchRestoresLibraryFilters() async throws {
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    let library = Mymedia_V1_Library.with {
      $0.id = UUID().uuidString
      $0.kind = "movie"
      $0.name = "电影"
    }
    let key = LibraryLists.key(client.address, library.id)
    defer { UserDefaults.standard.removeObject(forKey: key) }
    let rules = CatalogRules(values: ["year": "2024"], order: "rating_desc")
    let lists = LibraryLists(current: rules, saved: ["佳片": rules])
    lists.write(key)
    try await render(
      NavigationStack {
        VStack {
          CatalogSearch(
            client: client, selected: library, libraries: [library],
            library: .constant(library.id), search: "星河", global: false)
        }
      })
    #expect(LibraryLists.read(key) == lists)
    try await render(CatalogFilters(lists: .constant(lists)))
  }

  @Test @MainActor func collapsedMovieSetDisplaysAnchorAndCoveredPage() async throws {
    let data = """
      {"collapsed":true,"groups":[
        {"id":"series","title":"星河","poster":"","backdrop":"","summary":"上下篇",
        "hidden":false,"custom":true,"owned":2,"missing":0,"items":[
        {"key":"1","title":"上","date":"2010","future":false,"versions":[
        {"id":"a","path":"1.mp4","playable":true}]},
        {"key":"2","title":"下","date":"2011","future":false,"versions":[
        {"id":"b","path":"2.mp4","playable":true}]}]}]}
      """
    let sets = try JSONDecoder().decode(MovieSets.self, from: Data(data.utf8))
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    let query = CatalogQuery(library: UUID().uuidString, search: "", filter: "")
    for identifier in ["a", "b"] {
      let clip = Clip.with { $0.id = identifier }
      var pages = CatalogPages()
      pages.receive(.with { $0.items = [clip] })
      let wall = sets.wall(pages.items, merge: true)
      #expect(wall.count == (identifier == "a" ? 1 : 0))
      let browser = CatalogBrowser(
        client: client, kind: "movie", query: query, pages: pages, loading: false, sets: sets)
      try await render(NavigationStack { browser })
    }
  }
#endif

@Test @MainActor func damagedPosterCannotPartiallyTrimTheCache() throws {
  let configuration = ModelConfiguration(isStoredInMemoryOnly: true, cloudKitDatabase: .none)
  let container = try ModelContainer(
    for: MirrorImage.self, MirrorCheckpoint.self, configurations: configuration)
  let context = ModelContext(container)
  let state = MirrorCheckpoint("home")
  state.imageBytes = 9
  state.imageCount = 2
  context.insert(state)
  let first = MirrorImage(server: "home", path: "/images/one", references: 1)
  first.bytes = Data([1, 2, 3])
  first.byteCount = 3
  first.retry = .distantFuture
  first.cachedAt = Date(timeIntervalSince1970: 1)
  context.insert(first)
  let missing = MirrorImage(server: "home", path: "/images/two", references: 1)
  missing.retry = .distantFuture
  missing.cachedAt = Date(timeIntervalSince1970: 2)
  context.insert(missing)
  try context.save()
  #expect(throws: URLError.self) {
    try MirrorImage.trim(context, state: state, limit: 0)
  }
  #expect(!context.hasChanges)
  #expect(state.imageCount == 2 && state.imageBytes == 9)
  #expect(first.bytes == Data([1, 2, 3]))
}

@Test func invalidPosterDefersRetryWithoutLosingSeriesMetadata() async throws {
  let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let mirror = try LibraryMirror(directory: directory)
  let server = "http://localhost"
  let item = Clip.with {
    $0.id = "episode"
    $0.title = "星河"
    $0.thumbnail = "/images/episode"
  }
  let batch = LibraryDelta.with {
    $0.cursor = "first"
    $0.items = [item]
  }
  try await mirror.apply(batch, server: server, limit: 1 << 20)
  try await mirror.fillImages(server, limit: 4096) { _ in Data([0]) }
  try await mirror.fillImages(server, limit: 4096) { _ in
    Issue.record("失败后不应立即重试同一张海报")
    return Data()
  }
  let state = try await mirror.status(server)
  #expect(state.imageCount == 0 && state.count == 1 && state.cursor == "first")
}

#if os(macOS)
  @Test @MainActor func corruptViewingCheckpointRemainsReviewable() async throws {
    let address = "file:///offline-" + UUID().uuidString
    let session = UUID().uuidString
    let bytes = Data([0xff])
    let key = "MyMedia.pending." + address
    UserDefaults.standard.set([session: bytes], forKey: key)
    let journal = ProgressJournal.shared
    defer {
      journal.discardRejected(address, session: session, matching: bytes)
      UserDefaults.standard.removeObject(forKey: key)
    }
    await journal.replay(address) { _ in Issue.record("损坏的进度不应发送") }
    #expect(journal.rejected[address]?.contains(session) == true)
    try await render(RejectedProgress(client: PlaybackClient(address: address)))
    #expect(journal.pending(address)[session] == bytes)
  }
#endif
