import Foundation
import MyMediaAPI
import MyMediaUI

struct CatalogQuery: Hashable {
  let library: String
  let search: String
  let filter: String
  var allLibraries = false
  var group = ""
  var rules = CatalogRules()
  var globalCriteria = false
  // The server groups series by work in arrival order. Sort the resulting posters locally.
  var orderPostersByTitle = false

  static func workSearch(_ term: String, library: String?) -> Self {
    Self(
      library: library ?? "", search: term, filter: "", allLibraries: library == nil, group: "work",
      orderPostersByTitle: true)
  }

  static func libraryWall(_ library: String, kind: String, rules: CatalogRules) -> Self {
    var effective = rules
    if effective.order.isEmpty { effective.order = "added_desc" }
    var query = desktopLibrary(library, kind: kind, rules: effective)
    query.orderPostersByTitle = rules.order.isEmpty || rules.order == "pinyin_asc"
    return query
  }

  static func desktopLibrary(_ library: String, kind: String, rules: CatalogRules) -> Self {
    var effective = rules
    let grouped =
      ["anime", "series"].contains(kind)
      && (rules.order.isEmpty || rules.order == "added_desc")
    if grouped { effective.order = "added_desc" }
    return Self(
      library: library, search: "", filter: rules.state,
      group: grouped ? "work" : "", rules: effective)
  }

  // Custom sorts return individual episodes. Keep the first matching clip in sort order.
  func wallItems(_ items: [Clip], kind: String) -> [Clip] {
    guard group == "work" || (search.isEmpty && ["anime", "series"].contains(kind)) else {
      return items
    }
    var seen = Set<String>()
    return items.filter { $0.workKey.isEmpty || seen.insert($0.workKey).inserted }
  }

  func request(after cursor: String) -> Mymedia_V1_CatalogRequest {
    var request = Mymedia_V1_CatalogRequest()
    request.skipStats = true
    request.displayOnly = search.isEmpty && !allLibraries && (group.isEmpty || group == "work")
    request.includeProgress = true
    request.libraryID = allLibraries ? "" : library
    request.allLibraries = allLibraries
    request.searchGroup = group
    if !allLibraries {
      if group.isEmpty || (group == "work" && search.isEmpty) { request.sort = rules.order }
    }
    if !allLibraries || globalCriteria {
      request.criteria = rules.values.keys.sorted().map { key in
        var field = Mymedia_V1_FieldValue()
        field.key = key
        field.value = rules[key]
        return field
      }
    }
    request.query = search
    request.filter = filter
    request.after = cursor
    return request
  }
}

/// Reuse a fresh first page without extending its lifetime on each visit.
@MainActor
final class CatalogPreviewStore {
  private struct Key: Hashable {
    let endpoint: String
    let query: CatalogQuery
  }

  private struct Entry {
    let page: Mymedia_V1_CatalogResponse
    let created: ContinuousClock.Instant
  }

  static let shared = CatalogPreviewStore()
  private var entries: [Key: Entry] = [:]

  // The catalog already contains the favorite flag. Never trust a pre-mutation snapshot.
  func favorite(endpoint: String, item: String, since: ContinuousClock.Instant?) -> Bool? {
    let now = ContinuousClock.now
    return entries.filter { key, entry in
      guard key.endpoint == endpoint, entry.created.duration(to: now) < .seconds(15)
      else { return false }
      if let since { return entry.created > since }
      return true
    }.values.sorted { $0.created > $1.created }
      .lazy.compactMap { $0.page.items.first { $0.id == item }?.favorite }.first
  }

  func prepareSidebar(_ libraries: [Mymedia_V1_Library], address: String) async {
    guard let endpoint = URL(string: address) else { return }
    var posters: [URL] = []
    for source in libraries.prefix(3) {
      guard !Task.isCancelled else { return }
      let rules = LibraryLists.read(LibraryLists.key(address, source.id)).current
      let query = CatalogQuery.desktopLibrary(source.id, kind: source.kind, rules: rules)
      await warm(endpoint: address, query: query) {
        try await CatalogClient(address).fetch(query.request(after: ""))
      }
      if let page = read(endpoint: address, query: query) {
        let items = query.wallItems(page.items, kind: source.kind)
        for item in items.prefix(10) where !item.thumbnail.isEmpty {
          posters.append(endpoint.appending(path: item.artwork(width: 480)))
        }
      }
    }
    await prefetchArtwork(posters, pixels: 720)
  }

  // Warm one page at a time. Never replace a newer foreground response or evict
  // a page the user actually opened to make room for speculative work.
  func warm(
    endpoint: String, query: CatalogQuery,
    fetch: () async throws -> Mymedia_V1_CatalogResponse
  ) async {
    guard query.search.isEmpty, !query.library.isEmpty, !query.allLibraries,
      query.rules.order != "random", read(endpoint: endpoint, query: query) == nil
    else { return }
    entries = entries.filter { $0.value.created.duration(to: .now) < .seconds(45) }
    let token = generation
    guard entries.count < 6, !Task.isCancelled, let page = try? await fetch(), token == generation,
      !Task.isCancelled, entries.count < 6, entries[Key(endpoint: endpoint, query: query)] == nil
    else { return }
    save(page, endpoint: endpoint, query: query)
  }

  func freshPage(endpoint: String, query: CatalogQuery, now: ContinuousClock.Instant = .now)
    -> Mymedia_V1_CatalogResponse?
  {
    guard let entry = entries[Key(endpoint: endpoint, query: query)],
      entry.created.duration(to: now) < .seconds(15)
    else { return nil }
    return entry.page
  }

  private struct Batch: Hashable {
    let endpoint: String
    let library: String
    let ids: [String]
  }

  private struct Snapshot<Value> {
    let value: Value
    let created = ContinuousClock.now
  }

  private var collections: [Batch: Snapshot<MovieSets>] = [:]
  private var summaries: [Batch: Snapshot<[String: WorkSummary]>] = [:]
  private(set) var generation = 0

  func invalidate(_ endpoint: String) {
    generation &+= 1
    entries = entries.filter { $0.key.endpoint != endpoint }
    collections = collections.filter { $0.key.endpoint != endpoint }
    summaries = summaries.filter { $0.key.endpoint != endpoint }
  }

  private func recent<Value>(
    _ key: Batch,
    in storage: ReferenceWritableKeyPath<CatalogPreviewStore, [Batch: Snapshot<Value>]>,
    fetch: () async throws -> Value
  ) async throws -> Value {
    self[keyPath: storage] = self[keyPath: storage].filter {
      $0.value.created.duration(to: .now) < .seconds(15)
    }
    if let hit = self[keyPath: storage][key] { return hit.value }
    let token = generation
    let result = try await fetch()
    try Task.checkCancellation()
    if generation == token {
      if self[keyPath: storage].count >= 24,
        let oldest = self[keyPath: storage].min(by: { $0.value.created < $1.value.created })
      {
        self[keyPath: storage][oldest.key] = nil
      }
      self[keyPath: storage][key] = Snapshot(value: result)
    }
    return result
  }

  func movieSets(_ client: PlaybackClient, library: String) async throws -> MovieSets {
    try await recent(Batch(endpoint: client.address, library: library, ids: []), in: \.collections)
    {
      try await client.movieSets(library)
    }
  }

  func workSummaries(_ client: PlaybackClient, library: String, ids: [String]) async throws
    -> [String: WorkSummary]
  {
    try await recent(Batch(endpoint: client.address, library: library, ids: ids), in: \.summaries) {
      try await WorkSummary.read(client, library: library, ids: ids)
    }
  }

  func save(
    _ page: Mymedia_V1_CatalogResponse, endpoint: String, query: CatalogQuery,
    now: ContinuousClock.Instant = .now
  ) {
    guard !query.library.isEmpty, !query.allLibraries, query.search.isEmpty,
      query.rules.order != "random"
    else { return }
    let key = Key(endpoint: endpoint, query: query)
    guard !page.items.isEmpty else {
      entries[key] = nil
      return
    }
    if entries.count >= 6, entries[key] == nil,
      let oldest = entries.min(by: { $0.value.created < $1.value.created })
    {
      entries[oldest.key] = nil
    }
    entries[key] = Entry(page: page, created: now)
  }

  func read(endpoint: String, query: CatalogQuery, now: ContinuousClock.Instant = .now)
    -> Mymedia_V1_CatalogResponse?
  {
    let key = Key(endpoint: endpoint, query: query)
    guard let entry = entries[key] else { return nil }
    guard entry.created.duration(to: now) < .seconds(45) else {
      entries[key] = nil
      return nil
    }
    // A cursor from a previous snapshot must never drive pagination.
    var preview = entry.page
    preview.next = ""
    return preview
  }
}

struct CatalogPages {
  private var cursors = [""]
  // Reuse the same permutation on back navigation and after playback.
  private let shuffleStart =
    "random-" + UUID().uuidString.replacingOccurrences(of: "-", with: "").prefix(16) + ":"

  func request(_ query: CatalogQuery) -> Mymedia_V1_CatalogRequest {
    var request = query.request(after: cursor)
    if request.sort == "random" && cursor.isEmpty { request.after = String(shuffleStart) }
    return request
  }

  private(set) var items: [Clip] = []
  private(set) var next = ""
  private(set) var literalSearch = false
  var number: Int { cursors.count }
  var cursor: String { cursors.last ?? "" }

  mutating func move(back: Bool) {
    if back {
      guard number > 1 else { return }
      cursors.removeLast()
    } else {
      guard !next.isEmpty else { return }
      cursors.append(next)
    }
    items = []
    next = ""
  }

  private(set) var batchCount = 1
  private var loadedCursors = Set<String>()

  mutating func append(_ page: Mymedia_V1_CatalogResponse, after cursor: String) {
    guard !cursor.isEmpty, cursor == next, loadedCursors.insert(cursor).inserted else { return }
    var seen = Set(items.map(\.id))
    items.append(contentsOf: page.items.filter { seen.insert($0.id).inserted })
    next = loadedCursors.contains(page.next) ? "" : page.next
    batchCount += 1
  }

  // Build a complete replacement before publishing a restored scroll position.
  @MainActor func restoring(
    first: Mymedia_V1_CatalogResponse, batches: Int,
    fetch: (String) async throws -> Mymedia_V1_CatalogResponse
  ) async throws -> Self {
    var updated = self
    updated.receive(first)
    while updated.batchCount < batches && !updated.next.isEmpty {
      let cursor = updated.next
      let page = try await fetch(cursor)
      try Task.checkCancellation()
      updated.append(page, after: cursor)
    }
    return updated
  }

  mutating func receive(_ page: Mymedia_V1_CatalogResponse) {
    batchCount = 1
    loadedCursors.removeAll()
    literalSearch = page.literalSearch
    items = page.items
    next = page.next
  }
}

/// Keep the last good page visible across temporary network failures.
@MainActor
func refreshSmartList(every interval: Duration = .seconds(30), update: () async throws -> Void)
  async
{
  while !Task.isCancelled {
    do {
      try await Task.sleep(for: interval)
      try Task.checkCancellation()
      try await update()
    } catch is CancellationError {
      return
    } catch {
      continue
    }
  }
}

// Appending another page must not change the identity of an in-flight summary request.
struct WallSummaryQueue {
  private var attempted: Set<String> = []
  private(set) var failed: Set<String> = []

  var waitingForFirstBatch: Bool { attempted.isEmpty }

  func pending(_ items: [Clip]) -> [String] {
    Array(items.lazy.map(\.id).filter { !attempted.contains($0) }.prefix(50))
  }

  mutating func finish(_ ids: [String], success: Bool) {
    attempted.formUnion(ids)
    if !success { failed.formUnion(ids) }
  }

  mutating func retry() {
    attempted.subtract(failed)
    failed.removeAll()
  }
}
