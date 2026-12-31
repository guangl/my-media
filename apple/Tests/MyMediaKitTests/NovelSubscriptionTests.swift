import Foundation
import Testing

@testable import MyMediaKit

@Test func novelCopiesSurviveOfflineRestartAndInterruptedUpdates() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let id = UUID().uuidString.lowercased()
  let store = NovelStore(address: "https://home", root: root)
  let other = NovelStore(address: "https://away", root: root)
  func copy(_ revision: Int, _ chapters: [String]) throws -> Data {
    try JSONSerialization.data(withJSONObject: [
      "id": id, "title": "月夜", "revision": revision,
      "chapters": chapters.map { ["id": $0, "title": $0, "body": "月亮升起了"] },
    ])
  }
  let initial = try copy(1, ["甲", "丙"])
  try await store.save(initial, id: id)
  let restarted = NovelStore(address: "https://home", root: root)
  #expect(try await other.list().isEmpty)
  #expect(try await restarted.list().map(\.id) == [id])
  let first = try await restarted.read(id)
  #expect(first.position(for: nil) == 0)
  #expect(first.position(for: "丙") == 1)
  try await restarted.save(copy(2, ["甲", "乙", "丙"]), id: id)
  for broken in [
    Data(initial.prefix(20)), initial, try copy(3, []), try copy(3, ["丙"]),
    try copy(3, ["甲", "甲", "乙", "丙"]),
  ] {
    await #expect(throws: (any Error).self) { try await restarted.save(broken, id: id) }
  }
  await #expect(throws: (any Error).self) { try await restarted.save(initial, id: "../book") }
  await #expect(throws: (any Error).self) { try await restarted.remove("../book") }
  let updated = try await store.read(id)
  #expect(updated.revision == 2)
  #expect(updated.position(for: "丙") == 2)
  try await store.remove(id)
  #expect(try await restarted.list().isEmpty)
}

@Test func novelRequestsOnlySendBookFields() throws {
  let service = SubscriptionService(address: "https://server")
  let request = try service.makeRequest(
    "novels",
    .init(
      link: "https://books/1", operation: "subscribe", name: "月夜", links: "#list a",
      body: "article", reverse: true))
  #expect(request.url?.path == "/api/subscriptions/novels")
  let body = try #require(request.httpBody)
  let fields = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
  #expect(Set(fields.keys) == ["op", "name", "link", "links", "body", "reverse"])
  #expect(fields["op"] as? String == "subscribe")
}

#if os(macOS)
  @Suite(.serialized, ExclusiveAppKitInput()) @MainActor struct NovelShelfInteractionTests {
    @Test func opensNovelShelfEvenWhenVideosAreUnavailable() async throws {
      let fixture = SubscriptionFixture()
      fixture.failNext = "state"
      let screen = SubscriptionWindow(SubscriptionsView(service: fixture.service))
      defer { screen.close() }
      try await screen.wait("subscription navigation") { screen.rows >= 2 }
      try screen.press(row: 0, fromStart: 60)
      try await screen.wait("novel shelf") { fixture.requests("novels").count == 1 }
      #expect(fixture.requests("novels").first?["op"] as? String == "list")
    }
  }
#endif
