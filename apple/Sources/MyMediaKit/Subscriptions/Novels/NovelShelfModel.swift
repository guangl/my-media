import Combine
import Foundation
import SwiftUI

@MainActor final class NovelShelfModel: ObservableObject {
  enum Removal {
    case download(LocalNovel)
    case subscription(NovelList.Book)

    var title: String {
      switch self {
      case .download: "移除本机副本"
      case .subscription: "取消订阅"
      }
    }

    var detail: String {
      switch self {
      case .download(let local): "从本机移除《\(local.title)》，服务器上的订阅保持不变。"
      case .subscription(let book): "服务器会删除《\(book.title)》的全部章节，已下载的本机副本会保留。"
      }
    }
  }

  let store: NovelStore
  private let service: SubscriptionService
  @Published private(set) var downloads: [LocalNovel] = []
  @Published private(set) var remote: [NovelList.Book]?
  @Published private(set) var network = ""
  @Published private(set) var message = ""
  @Published private(set) var busy = false
  @Published var adding = false
  @Published var removal: Removal?
  @Published var draft = SubscriptionRequest(operation: "subscribe")

  init(service: SubscriptionService, root: URL = .applicationSupportDirectory) {
    self.service = service
    store = NovelStore(address: service.address, root: root)
  }

  func reloadDownloads() async {
    do { downloads = try await store.list() } catch { message = error.localizedDescription }
  }

  func refresh() async {
    do {
      let data = try await service.send("novels", .init(operation: "list"))
      try Task.checkCancellation()
      remote = try JSONDecoder().decode(NovelList.self, from: data).books
      network = ""
    } catch {
      if !Task.isCancelled { network = "无法连接小说服务，已下载的书仍可阅读。" }
    }
  }

  var interval: Duration {
    let soon = Int(Date().timeIntervalSince1970) + 5
    let syncing = remote?.contains { $0.active && ($0.checking || $0.next <= soon) } == true
    return .seconds(syncing ? 3 : 30)
  }

  func add() {
    message = ""
    adding = true
  }

  func cancel() {
    adding = false
    message = ""
  }

  func example() {
    draft = SubscriptionRequest(
      link: "https://www.gutenberg.org/cache/epub/24264/pg24264.txt",
      operation: "subscribe", name: "紅樓夢")
  }

  func field(_ key: WritableKeyPath<SubscriptionRequest, String?>) -> Binding<String> {
    Binding(get: { self.draft[keyPath: key] ?? "" }, set: { self.draft[keyPath: key] = $0 })
  }

  var reversed: Binding<Bool> {
    Binding(get: { self.draft.reverse ?? false }, set: { self.draft.reverse = $0 })
  }

  var confirming: Binding<Bool> {
    Binding(get: { self.removal != nil }, set: { if !$0 { self.removal = nil } })
  }

  func dismissRemoval() { removal = nil }

  func ask(_ choice: Removal) -> () -> Void {
    { self.removal = choice }
  }

  func confirm(_ choice: Removal) -> () -> Void {
    switch choice {
    case .subscription(let book):
      return action("remove", book)
    case .download(let local):
      return {
        Task {
          do {
            try await self.store.remove(local.id)
            await self.reloadDownloads()
          } catch { self.message = error.localizedDescription }
        }
      }
    }
  }

  func action(_ operation: String, _ book: NovelList.Book? = nil) -> () -> Void {
    {
      guard !self.busy else { return }
      self.busy = true
      self.message = ""
      let request =
        book == nil ? self.draft : SubscriptionRequest(key: book?.id, operation: operation)
      Task {
        defer { self.busy = false }
        do {
          let data = try await self.service.send("novels", request)
          if operation == "download", let book {
            try await self.store.save(data, id: book.id)
            await self.reloadDownloads()
          } else {
            self.adding = false
            self.draft = SubscriptionRequest(operation: "subscribe")
            await self.refresh()
          }
        } catch { self.message = error.localizedDescription }
      }
    }
  }
}
