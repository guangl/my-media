import Foundation
import Testing

@testable import MyMediaKit

@Test func validatesSourceDeletion() throws {
  var item = Clip()
  item.libraryID = UUID().uuidString
  item.id = UUID().uuidString
  item.revision = "123"
  let library = item.libraryID
  let intent = try DeletePlan.intent([item], library: library, scope: "episode")
  #expect(intent.items.first?.revision == 123)
  #expect(throws: URLError.self) {
    try DeletePlan.intent([item, item], library: library, scope: "version")
  }
  #expect(throws: URLError.self) {
    try DeletePlan.intent([item], library: UUID().uuidString, scope: "work")
  }
  item.revision = "stale"
  #expect(throws: URLError.self) {
    try DeletePlan.intent([item], library: library, scope: "version")
  }
  let plan = DeletePlan(
    token: UUID().uuidString, files: [.init(path: "a.mp4", links: 1, bytes: 3)], action: "delete",
    reclaimable: 3)
  #expect(throws: URLError.self) { try plan.confirmation("确认执行") }
  #expect(try plan.confirmation("确认永久删除").token == plan.token)
}

@Test @MainActor func livePlaybackDeletionPreview() async throws {
  let env = ProcessInfo.processInfo.environment
  guard let address = env["MYMEDIA_PLAYBACK_URL"], let sample = env["MYMEDIA_DELETION_SAMPLE"],
    let library = env["MYMEDIA_DELETION_LIBRARY"], URL(string: address)?.host == "127.0.0.1"
  else { return }
  let client = PlaybackClient(address: address)
  var req = Mymedia_V1_CatalogRequest()
  req.libraryID = library
  let rows = try await StatusClient.client(address).catalog(request: req).result.get().items
  let clip = try #require(rows.first { $0.path == sample })
  let flow = DeletionFlow()
  flow.begin(clip)
  #expect(flow.selected == [clip.id])
  var finished = false
  let action = SourceDeletion(
    client: client, clip: clip, episodes: [clip], finished: {}, model: flow)
  #if os(macOS)
    try await render(action.panel)
  #endif
  flow.scope = "batch"
  flow.selected.removeAll()
  await flow.perform(client: client, clip: clip, episodes: [clip]) { finished = true }
  #expect(flow.plan == nil && !finished && !flow.message.isEmpty)
  flow.selected.insert(clip.id)
  await flow.perform(client: client, clip: clip, episodes: [clip]) { finished = true }
  let plan = try #require(flow.plan)
  try #require(
    plan.files.map(\.path) == [sample] && sample.hasSuffix("/delete-probe/Disposable.mp4"))
  #expect(plan.files.first?.bytes ?? 0 > 0)
  #if os(macOS)
    try await render(action.panel)
  #endif
  flow.phrase = "确认永久删除"
  await flow.perform(client: client, clip: clip, episodes: [clip]) { finished = true }
  #expect(finished && !flow.shown && flow.plan == nil && flow.phrase.isEmpty)
}
