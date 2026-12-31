import Foundation
import SwiftData

struct DownloadFilters: Equatable {
  enum Transfer: String, CaseIterable {
    case all = "全部下载"
    case playable = "本机可播"
    case queued = "排队或下载中"
    case paused = "已暂停"
    case failed = "失败或待重试"
    case unavailable = "本机文件不可用"

    func filter(_ scope: Predicate<OfflineCopy>) -> Predicate<OfflineCopy> {
      switch self {
      case .all: return scope
      case .playable, .unavailable:
        return #Predicate { scope.evaluate($0) && $0.size > 0 && $0.received == $0.size }
      case .queued:
        return #Predicate { scope.evaluate($0) && $0.queued && $0.problem.isEmpty }
      case .paused:
        return #Predicate {
          scope.evaluate($0) && !$0.queued && $0.problem.isEmpty
            && ($0.size <= 0 || $0.received != $0.size)
        }
      case .failed:
        return #Predicate { scope.evaluate($0) && !$0.problem.isEmpty }
      }
    }
  }

  enum Viewing: String, CaseIterable {
    case all = "全部进度"
    case unwatched = "未看"
    case watching = "观看中"
    case watched = "已看"

    func filter(_ scope: Predicate<OfflineCopy>) -> Predicate<OfflineCopy> {
      switch self {
      case .all: return scope
      case .unwatched:
        return #Predicate { scope.evaluate($0) && !$0.watched && $0.position <= 0 }
      case .watching:
        return #Predicate { scope.evaluate($0) && !$0.watched && $0.position > 0 }
      case .watched:
        return #Predicate { scope.evaluate($0) && $0.watched }
      }
    }
  }

  enum Order: String, CaseIterable {
    case priority = "优先下载在前"
    case title = "按片名"
    case largest = "大文件在前"

    var descriptors: [SortDescriptor<OfflineCopy>] {
      var sort: [SortDescriptor<OfflineCopy>] = [SortDescriptor(\.title), SortDescriptor(\.item)]
      switch self {
      case .priority: sort.insert(SortDescriptor(\.priority, order: .reverse), at: 0)
      case .title: break
      case .largest: sort.insert(SortDescriptor(\.size, order: .reverse), at: 0)
      }
      return sort
    }
  }

  var transfer = Transfer.all
  var viewing = Viewing.all
  var order = Order.priority

  var summary: String {
    [
      transfer == .all ? nil : transfer.rawValue,
      viewing == .all ? nil : viewing.rawValue,
      order == .priority ? nil : order.rawValue,
    ].compactMap { $0 }.joined(separator: " · ")
  }
}

extension DownloadStore {
  func playableCopy(_ row: OfflineCopy) -> Bool {
    isDownloaded(row) && row.clip?.id == row.item
  }

  func rows(
    _ server: String, search: String = "", offset: Int = 0, lookAhead: Bool = false,
    selection: [String] = [], filters: DownloadFilters = DownloadFilters()
  ) throws -> [OfflineCopy] {
    let all = selection.isEmpty
    let term = search.trimmingCharacters(in: .whitespacesAndNewlines)
    let scope = #Predicate<OfflineCopy> {
      $0.server == server && (all || selection.contains($0.item))
        && (term.isEmpty || $0.title.localizedStandardContains(term))
    }
    var request = FetchDescriptor<OfflineCopy>(
      predicate: filters.viewing.filter(filters.transfer.filter(scope)),
      sortBy: filters.order.descriptors)
    let limit = lookAhead ? 51 : 50
    guard filters.transfer == .playable || filters.transfer == .unavailable else {
      request.fetchLimit = limit
      request.fetchOffset = max(0, offset)
      return try context.fetch(request)
    }

    // SwiftData knows the byte count but not whether the local file still exists.
    // Count only verified matches toward the offset and the next-page hint.
    request.includePendingChanges = false
    var skip = max(0, offset)
    var matches = [OfflineCopy]()
    for row in try context.fetch(request, batchSize: 100) {
      try Task.checkCancellation()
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
