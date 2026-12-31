import Foundation
import SwiftData

struct DownloadFilters: Equatable {
  enum Transfer: String, CaseIterable {
    case all = "全部下载"
    case playable = "本机可播"
    case queued = "排队或下载中"
    case queue = "队列中（含重试）"
    case attention = "需处理"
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
      case .queue:
        return #Predicate { scope.evaluate($0) && $0.queued }
      case .attention:
        return #Predicate {
          scope.evaluate($0) && !$0.queued
            && (!$0.problem.isEmpty || ($0.size > 0 && $0.size == $0.received))
        }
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
    case unfinished = "未看完"
    case unwatched = "未看"
    case watching = "观看中"
    case watched = "已看"

    func filter(_ scope: Predicate<OfflineCopy>) -> Predicate<OfflineCopy> {
      switch self {
      case .all: return scope
      case .unfinished:
        return #Predicate { scope.evaluate($0) && !$0.watched }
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
