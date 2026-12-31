import Foundation
import SwiftData

extension DownloadStore {
  func playableCopy(_ row: OfflineCopy) -> Bool {
    isDownloaded(row) && row.clip?.id == row.item
  }

  private func request(
    _ server: String, search: String, selection: [String], filters: DownloadFilters
  ) -> FetchDescriptor<OfflineCopy> {
    let all = selection.isEmpty
    let term = search.trimmingCharacters(in: .whitespacesAndNewlines)
    let scope = #Predicate<OfflineCopy> {
      $0.server == server && (all || selection.contains($0.item))
        && (term.isEmpty || $0.title.localizedStandardContains(term))
    }
    return FetchDescriptor<OfflineCopy>(
      predicate: filters.viewing.filter(filters.transfer.filter(scope)),
      sortBy: filters.order.descriptors)
  }

  func rows(
    _ server: String, search: String = "", offset: Int = 0, lookAhead: Bool = false,
    selection: [String] = []
  ) throws -> [OfflineCopy] {
    var request = request(server, search: search, selection: selection, filters: DownloadFilters())
    request.fetchLimit = lookAhead ? 51 : 50
    request.fetchOffset = max(0, offset)
    return try context.fetch(request)
  }

  func downloadPage(_ page: DownloadsView.PageRequest) async throws -> [OfflineCopy] {
    let query = page.query
    try Task.checkCancellation()
    if !query.selection.isEmpty {
      return try rows(
        query.address, offset: page.offset, lookAhead: true, selection: query.selection)
    }
    return try await filteredRows(
      query.address, search: query.search, offset: page.offset,
      lookAhead: true, filters: query.filters)
  }

  func filteredRows(
    _ server: String, search: String = "", offset: Int = 0, lookAhead: Bool = false,
    selection: [String] = [], filters: DownloadFilters = DownloadFilters()
  ) async throws -> [OfflineCopy] {
    let generation = revision
    var request = request(server, search: search, selection: selection, filters: filters)
    let limit = lookAhead ? 51 : 50
    guard [.playable, .unavailable, .queue, .attention].contains(filters.transfer) else {
      request.fetchLimit = limit
      request.fetchOffset = max(0, offset)
      return try context.fetch(request)
    }

    // SwiftData knows the byte count but not whether the local file still exists.
    // Count only verified matches toward the offset and the next-page hint.
    request.includePendingChanges = false
    var skip = max(0, offset)
    var matches = [OfflineCopy]()
    let candidates = try context.fetch(request, batchSize: 50)
    for index in candidates.indices {
      if index > 0 && index.isMultiple(of: 50) {
        await Task.yield()
        guard revision == generation else { throw CancellationError() }
      }
      try Task.checkCancellation()
      let row = candidates[index]
      guard playableCopy(row) == (filters.transfer == .playable) else { continue }
      if skip > 0 {
        skip -= 1
        continue
      }
      matches.append(row)
      if matches.count == limit { break }
    }
    return matches
  }
}

extension DownloadsView {
  struct Query: Equatable {
    let address: String
    let selection: [String]
    let search: String
    let filters: DownloadFilters
  }

  struct PageRequest: Equatable {
    let query: Query
    let offset: Int
    let revision: Int
  }

  struct Page {
    let rows: [OfflineCopy]
    let more: Bool
    let offset: Int
  }

  static func visiblePage(_ page: [OfflineCopy], at offset: Int) -> Page {
    let start = page.isEmpty ? max(0, offset - 50) : offset
    return Page(rows: Array(page.prefix(50)), more: page.count > 50, offset: start)
  }
}
