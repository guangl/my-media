import Foundation
import MyMediaKit
import SwiftData
import Testing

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
