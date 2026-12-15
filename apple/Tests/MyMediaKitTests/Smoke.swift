import Foundation
import MyMediaKit
import SwiftData
import Testing

#if os(macOS)
  import SwiftUI
#endif

@Test @MainActor func pagination() throws {
  let config = ModelConfiguration(isStoredInMemoryOnly: true, cloudKitDatabase: .none)
  let store = try ModelContainer(for: LibraryCard.self, configurations: config)
  let context = store.mainContext
  for number in 100...224 { context.insert(LibraryCard(id: String(number), title: "电影")) }
  try context.save()
  let first = try LibraryCard.page(context, limit: 500)
  #expect(first.count == 100)
  let cursor = try #require(first.last?.stableID)
  let next = try LibraryCard.page(context, after: cursor)
  #expect(next.count == 25)
  #expect(next.first?.stableID == "200")
}
@Test func invalidAddress() async {
  await #expect(throws: URLError.self) { try await StatusClient.fetch("file:///tmp") }
}
@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_TEST_URL"] != nil))
func liveStatus() async throws {
  let env = ProcessInfo.processInfo.environment
  let url = try #require(env["MYMEDIA_TEST_URL"])
  let status = try await StatusClient.fetch(url)
  #expect(status.database == (env["MYMEDIA_EXPECT_DATABASE"] ?? "connected"))
}
@Test(
  .enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_TEST_TASK"] != nil),
  .timeLimit(.minutes(1)))
func liveTasks() async throws {
  let env = ProcessInfo.processInfo.environment
  let url = try #require(env["MYMEDIA_TEST_URL"])
  let id = try #require(env["MYMEDIA_TEST_TASK"])
  let row = try #require(try await StatusClient.tasks(url, id: id).first)
  #expect(row.id == id)
  var iterator = try StatusClient.watch(url).makeAsyncIterator()
  let snapshot = try await iterator.next()
  #expect(snapshot?.contains(row) == true)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_SAVED_SUITE"] != nil))
  @MainActor func savedConnection() async throws {
    let env = ProcessInfo.processInfo.environment
    let name = try #require(env["MYMEDIA_SAVED_SUITE"])
    try #require(name.hasPrefix("mymedia_test."))
    let defaults = try #require(UserDefaults(suiteName: name))
    if let address = env["MYMEDIA_TEST_URL"] {
      defaults.set(address, forKey: "server")
      #expect(defaults.synchronize())
      return
    }
    defer { defaults.removePersistentDomain(forName: name) }
    let address = try #require(defaults.string(forKey: "server"))
    let metrics = try #require(URL(string: address + "/metrics"))
    func subscribed() async throws -> Bool {
      let (data, _) = try await URLSession.shared.data(from: metrics)
      return String(data: data, encoding: .utf8)?.contains("mymedia_task_streams 1\n") == true
    }
    #expect(try await !subscribed())
    let host = NSHostingView(rootView: ConnectionView().defaultAppStorage(defaults))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 720, height: 480),
      styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    for _ in 0..<50 {
      if try await subscribed() { return }
      try await Task.sleep(for: .milliseconds(100))
    }
    Issue.record("启动后未使用上次保存的地址订阅任务")
  }
#endif
