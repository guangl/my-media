#if os(macOS)
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  private actor NovelSource {
    let id = UUID().uuidString
    var revision = 1
    var subscribed = false
    var paused = false
    var calls: [String] = []

    func response(_ request: URLRequest) throws -> (Data, URLResponse) {
      let data = try #require(request.httpBody)
      let input = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
      let operation = try #require(input["op"] as? String)
      calls.append(operation)
      var response: [String: Any] = [:]
      switch operation {
      case "subscribe":
        if input["name"] as? String != "明月" { throw URLError(.badURL) }
        subscribed = true
      case "list":
        let book: [String: Any] = [
          "id": id, "title": "明月", "latest": "初雪", "error": "部分章节待重试", "count": 2, "checked": 10,
          "revision": revision, "enabled": !paused, "finished": false, "checking": false, "next": 1,
        ]
        response = ["books": subscribed ? [book] : []]
      case "refresh": revision += 1
      case "pause": paused = true
      case "resume": paused = false
      case "download":
        response = [
          "id": id, "title": "明月", "revision": revision,
          "chapters": [
            ["id": "1", "title": "秋日", "body": "月亮升起了"],
            ["id": "2", "title": "初雪", "body": "天边落下第一片雪"],
          ],
        ]
      case "remove": subscribed = false
      default: throw URLError(.cannotConnectToHost)
      }
      let url = try #require(request.url)
      let header = try #require(
        HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil))
      return (try JSONSerialization.data(withJSONObject: response), header)
    }
  }

  @Suite(.serialized, ExclusiveAppKitInput()) @MainActor struct NovelWorkflowTests {
    @Test func novelManagementAndReader() async throws {
      let source = NovelSource()
      let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
      defer {
        try? FileManager.default.removeItem(at: root)
        UserDefaults.standard.removeObject(forKey: "novel.chapter." + source.id)
      }
      let service = SubscriptionService(
        address: "https://shelf.invalid",
        transport: SubscriptionTransport { try await source.response($0) })
      let model = NovelShelfModel(service: service, root: root)
      let screen = SubscriptionWindow(NavigationStack { NovelShelf(model: model) })
      defer { screen.close() }
      try await screen.wait("empty shelf") { model.remote?.isEmpty == true }
      try await subscribe(model, screen)
      #expect(model.interval == .seconds(3))
      let book = try #require(model.remote?.first)
      model.action("pause", book)()
      try await screen.wait("paused") { model.remote?.first?.active == false && !model.busy }
      #expect(model.interval == .seconds(30))
      model.action("resume", book)()
      try await screen.wait("resumed") { model.remote?.first?.active == true && !model.busy }
      model.action("download", book)()
      try await screen.wait("downloaded") { model.downloads.count == 1 && !model.busy }
      let local = try #require(model.downloads.first)
      model.action("refresh", book)()
      try await screen.wait("new version") { model.remote?.first?.revision == 2 && !model.busy }
      model.action("download", book)()
      try await screen.wait("updated") { model.downloads.first?.revision == 2 && !model.busy }
      try await read(local, store: model.store)
      try await openDownload(model)
      try await remove(model, book, local, screen)
      let calls = await source.calls
      #expect(calls.filter { $0 == "subscribe" }.count == 2)
    }

    private func subscribe(_ model: NovelShelfModel, _ screen: SubscriptionWindow) async throws {
      model.add()
      try await screen.wait("new book sheet") { screen.window.attachedSheet != nil }
      model.field(\.name).wrappedValue = "明月"
      try await screen.wait("draft without link") { model.draft.link == nil }
      model.example()
      #expect(model.field(\.name).wrappedValue == "紅樓夢")
      #expect(!model.reversed.wrappedValue)
      model.reversed.wrappedValue = true
      model.action("subscribe")()
      model.action("subscribe")()
      try await screen.wait("failed subscription preserves draft") {
        !model.message.isEmpty && !model.busy
      }
      #expect(model.reversed.wrappedValue)
      model.cancel()
      try await screen.wait("editor closed") { screen.window.attachedSheet == nil }
      model.add()
      model.field(\.name).wrappedValue = "明月"
      model.action("subscribe")()
      try await screen.wait("new title") { model.remote?.count == 1 && !model.busy }
    }

    private func openDownload(_ model: NovelShelfModel) async throws {
      let screen = SubscriptionWindow(NavigationStack { NovelShelf(model: model) })
      defer { screen.close() }
      try await screen.wait("local and online") { screen.rows >= 4 }
      try screen.press(row: 1, fromStart: 60)
      try await screen.wait("left shelf for reading") { screen.rows == 0 }
    }

    @Test func novelShelfSortsAndSkipsDamagedCopies() async throws {
      let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: root) }
      let store = NovelStore(address: "https://library.invalid", root: root)
      for name in ["Book 10", "Book 2"] {
        let key = UUID().uuidString
        let bytes = try JSONSerialization.data(withJSONObject: [
          "id": key, "title": name, "revision": 1,
          "chapters": [["id": "first", "title": "初雪", "body": "冬天的第一场雪"]],
        ])
        try await store.save(bytes, id: key)
      }
      let files = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil)
      let folder = try #require(
        (files?.allObjects as? [URL])?.first { $0.pathExtension == "json" }?
          .deletingLastPathComponent())
      try Data().write(to: folder.appending(path: "broken.json"))
      let names = try await store.list().map(\.title)
      #expect(names == ["Book 2", "Book 10"])
    }

    private func remove(
      _ model: NovelShelfModel, _ book: NovelList.Book, _ local: LocalNovel,
      _ screen: SubscriptionWindow
    ) async throws {
      let subscription = NovelShelfModel.Removal.subscription(book)
      model.ask(subscription)()
      try await screen.wait("confirm unsubscribe") { model.confirming.wrappedValue }
      #expect(subscription.title == "取消订阅" && subscription.detail.contains("明月"))
      model.confirming.wrappedValue = false
      model.confirm(subscription)()
      try await screen.wait("unsubscribed") { model.remote?.isEmpty == true && !model.busy }
      #expect(model.downloads.count == 1)
      let download = NovelShelfModel.Removal.download(local)
      model.ask(download)()
      try await screen.wait("confirm removal") { model.confirming.wrappedValue }
      #expect(download.title == "移除本机副本" && download.detail.contains("明月"))
      model.dismissRemoval()
      model.confirm(download)()
      try await screen.wait("local file deleted") { model.downloads.isEmpty }
      model.confirm(download)()
      try await screen.wait("missing file reported") { !model.message.isEmpty }
      let missing = NovelReading(store: model.store, local: local)
      let reader = SubscriptionWindow(NovelReader(state: missing))
      defer { reader.close() }
      try await reader.wait("missing local copy") { missing.failed }
    }

    private func read(_ local: LocalNovel, store: NovelStore) async throws {
      let state = NovelReading(store: store, local: local)
      let screen = SubscriptionWindow(NovelReader(state: state))
      defer { screen.close() }
      try await screen.wait("reader") { state.book != nil }
      state.select(-1)()
      #expect(state.index == 0)
      state.showContents()
      try await screen.wait("contents") { screen.window.attachedSheet != nil }
      state.closeContents()
      try await screen.wait("closed") { screen.window.attachedSheet == nil }
      state.showContents()
      try await screen.wait("contents again") { screen.window.attachedSheet != nil }
      state.select(1)()
      try await screen.wait("chapter 2") { state.index == 1 && !state.contents }
      let restarted = NovelReading(store: store, local: local)
      await restarted.load()
      #expect(restarted.index == 1)
    }

    @Test func novelStatusAndFailurePaths() async throws {
      let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
      try Data().write(to: root)
      defer { try? FileManager.default.removeItem(at: root) }
      let service = SubscriptionService(
        address: "https://offline.invalid",
        transport: SubscriptionTransport { _ in throw URLError(.notConnectedToInternet) })
      let model = NovelShelfModel(service: service, root: root)
      let screen = SubscriptionWindow(NovelShelf(model: model))
      defer { screen.close() }
      try await screen.wait("offline and unreadable") {
        !model.network.isEmpty && !model.message.isEmpty
      }
      func status(
        enabled: Bool = true, finished: Bool = false, checking: Bool = false, error: String = "",
        checked: Int = 0
      ) -> String {
        NovelList.Book(
          id: "x", title: "月亮", latest: "", error: error, count: 0, revision: 0, checked: checked,
          next: 0, enabled: enabled, finished: finished, checking: checking
        ).status
      }
      #expect(status(finished: true) == "已完结")
      #expect(status(enabled: false) == "已暂停")
      #expect(status(checking: true) == "同步中")
      #expect(status(error: "重试") == "待重试")
      #expect(status() == "等待同步")
      #expect(status(checked: 1) == "追更中")
    }
  }
#endif
