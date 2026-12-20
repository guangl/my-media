import Foundation

struct CatalogQuery: Hashable {
  let library: String
  let search: String
  let filter: String
  var allLibraries = false
  var group = ""
  var rules = CatalogRules()

  static func libraryWall(_ library: String, kind: String, rules: CatalogRules) -> Self {
    let group = ["anime", "series"].contains(kind) ? "work" : ""
    return Self(
      library: library, search: "", filter: rules.state, group: group,
      rules: rules.libraryWallRules)
  }

  static func desktopLibrary(_ library: String, kind: String, rules: CatalogRules) -> Self {
    if ["anime", "series"].contains(kind), rules.order.isEmpty || rules.order == "added_desc" {
      return libraryWall(library, kind: kind, rules: rules)
    }
    return Self(library: library, search: "", filter: rules.state, rules: rules)
  }

  // Custom sorts return individual episodes. Keep the first matching clip in sort order.
  func wallItems(_ items: [Clip], kind: String) -> [Clip] {
    guard search.isEmpty, ["anime", "series"].contains(kind) else { return items }
    var seen = Set<String>()
    return items.filter { $0.workKey.isEmpty || seen.insert($0.workKey).inserted }
  }

  func request(after cursor: String) -> Mymedia_V1_CatalogRequest {
    var request = Mymedia_V1_CatalogRequest()
    request.skipStats = true
    request.includeProgress = true
    request.libraryID = allLibraries ? "" : library
    request.allLibraries = allLibraries
    request.searchGroup = group
    if !allLibraries {
      if group.isEmpty || (group == "work" && search.isEmpty) { request.sort = rules.order }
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

/// Small first-page snapshots for back navigation. Always revalidate with the server.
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
