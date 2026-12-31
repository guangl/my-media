import Foundation
import SwiftData

struct DownloadQuery: Equatable {
  enum Status: String, CaseIterable {
    case all = "全部状态"
    case playable = "本机可播"
    case unwatched = "可播 · 未看完"
    case watched = "可播 · 已看"
    case queued = "队列中"
    case paused = "已暂停"
    case attention = "需处理"
  }

  enum Order: String, CaseIterable {
    case priority = "默认排序"
    case title = "按名称"
    case size = "大文件优先"

    var descriptors: [SortDescriptor<OfflineCopy>] {
      let names: [SortDescriptor<OfflineCopy>] = [SortDescriptor(\.title), SortDescriptor(\.item)]
      switch self {
      case .priority: return [SortDescriptor(\.priority, order: .reverse)] + names
      case .title: return names
      case .size: return [SortDescriptor(\.size, order: .reverse)] + names
      }
    }
  }

  var search = ""
  var status = Status.all
  var order = Order.priority
  var term: String { search.trimmingCharacters(in: .whitespacesAndNewlines) }

  // Bytes alone cannot establish playability. Restrict the candidates in SwiftData,
  // then verify the session, metadata and actual file before counting page matches.
  func candidates(_ server: String) -> Predicate<OfflineCopy> {
    let term = self.term
    switch status {
    case .queued, .paused, .attention:
      let queued = status == .queued
      return #Predicate {
        $0.server == server && $0.queued == queued
          && (term.isEmpty || $0.title.localizedStandardContains(term))
      }
    case .playable, .unwatched, .watched:
      return #Predicate {
        $0.server == server && $0.size > 0 && $0.received == $0.size
          && (term.isEmpty || $0.title.localizedStandardContains(term))
      }
    case .all:
      return #Predicate {
        $0.server == server && (term.isEmpty || $0.title.localizedStandardContains(term))
      }
    }
  }
}

extension DownloadStore {
  func playableDownload(_ row: OfflineCopy) -> Bool {
    isDownloaded(row) && row.clip?.id == row.item
  }

  private func matchesStatus(_ row: OfflineCopy, status: DownloadQuery.Status) -> Bool {
    switch status {
    case .all: true
    case .queued: row.queued && !playableDownload(row)
    case .paused: !row.queued && !row.ready && row.problem.isEmpty
    case .attention: !row.queued && (row.ready || !row.problem.isEmpty) && !playableDownload(row)
    case .playable: playableDownload(row)
    case .watched: row.watched && playableDownload(row)
    case .unwatched: !row.watched && playableDownload(row)
    }
  }

  func downloadPage(_ page: DownloadRequest) async throws -> [OfflineCopy] {
    try Task.checkCancellation()
    if !page.selection.isEmpty {
      return try rows(page.server, offset: page.offset, lookAhead: true, selection: page.selection)
    }
    let query = page.query
    var request = FetchDescriptor<OfflineCopy>(
      predicate: query.candidates(page.server), sortBy: query.order.descriptors)
    if query.status == .all {
      request.fetchOffset = page.offset
      request.fetchLimit = 51
      return try context.fetch(request)
    }

    // A revision is published after saving. Batched reads require committed rows.
    request.includePendingChanges = false
    let candidates = try context.fetch(request, batchSize: 50)
    var hits = [OfflineCopy]()
    var skip = page.offset
    for index in candidates.indices {
      if index > 0 && index.isMultiple(of: 50) {
        await Task.yield()
        try Task.checkCancellation()
        guard revision == page.revision else { throw CancellationError() }
      }
      let row = candidates[index]
      guard matchesStatus(row, status: query.status) else { continue }
      if skip > 0 {
        skip -= 1
        continue
      }
      hits.append(row)
      if hits.count == 51 { break }
    }
    return hits
  }
}

struct DownloadRequest: Equatable {
  let server: String
  let selection: [String]
  let query: DownloadQuery
  let offset: Int
  let revision: Int
}

extension DownloadsView {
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
