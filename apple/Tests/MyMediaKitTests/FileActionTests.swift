import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import SwiftUI
#endif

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
  item.path = "other.mp4"
  #expect(!plan.includes([item]))
  item.path = "a.mp4"
  #expect(plan.includes([item]))
  #expect(!plan.verified(by: .init(completed: 1, verifiedDelete: nil)))
  #expect(!plan.verified(by: .init(completed: 1, verifiedDelete: UUID().uuidString)))
  #expect(!plan.verified(by: .init(completed: 0, verifiedDelete: plan.token)))
  #expect(plan.verified(by: .init(completed: 1, verifiedDelete: plan.token)))
}

@Test @MainActor func livePlaybackDeletionPreview() async throws {
  let env = ProcessInfo.processInfo.environment
  guard let address = env["MYMEDIA_PLAYBACK_URL"], let sample = env["MYMEDIA_DELETION_SAMPLE"],
    let library = env["MYMEDIA_DELETION_LIBRARY"], URL(string: address)?.host == "127.0.0.1"
  else { return }
  let client = PlaybackClient(address: address)
  var req = Mymedia_V1_CatalogRequest()
  req.libraryID = library
  let rows = try await StatusClient.client(address).catalog(request: req).items
  let clip = try #require(rows.first { $0.path == sample })
  let flow = DeletionFlow()
  flow.begin(clip)
  #expect(flow.selected == [clip.id])
  var finished = false
  let action = SourceDeletion(
    client: client, clip: clip, episodes: [clip], finished: {}, model: flow)
  #if os(macOS)
    try await render(action)
  #endif
  flow.scope = "batch"
  flow.selected.removeAll()
  await flow.perform(client: client, clip: clip, episodes: [clip]) { finished = true }
  #expect(flow.plan == nil && !finished && !flow.message.isEmpty)
  #if os(macOS)
    var second = clip
    second.id = UUID().uuidString
    second.path = "/other/alternate.mp4"
    let batch = SourceDeletion(
      client: client, clip: clip, episodes: [clip, second], finished: {}, model: flow)
    try await render(batch)
    #expect(flow.selected.isEmpty && !flow.message.isEmpty)
  #endif
  flow.selected.insert(clip.id)
  await flow.perform(client: client, clip: clip, episodes: [clip]) { finished = true }
  let plan = try #require(flow.plan)
  try #require(
    plan.files.map(\.path) == [sample] && sample.hasSuffix("/delete-probe/Disposable.mp4"))
  #expect(plan.files.first?.bytes ?? 0 > 0)
  #if os(macOS)
    try await render(action)
  #endif
  let revision = ViewingChanges.shared.revision(address)
  let generation = CatalogPreviewStore.shared.generation
  flow.phrase = "确认永久删除"
  await flow.perform(client: client, clip: clip, episodes: [clip]) { finished = true }
  #expect(finished && !flow.shown && flow.plan == nil && flow.phrase.isEmpty)
  #expect(!FileManager.default.fileExists(atPath: sample))
  #expect(try await client.clips([clip.id]).isEmpty)
  #expect(ViewingChanges.shared.revision(address) > revision)
  #expect(CatalogPreviewStore.shared.generation > generation)

  try await checkRejectedDeletion(action, plan: plan)
}

@MainActor private func checkRejectedDeletion(_ action: SourceDeletion, plan: DeletePlan)
  async throws
{
  // A rejected execution must stay visible, even if its plan looked valid.
  let flow = action.model
  let clip = action.clip
  let client = action.client
  flow.begin(clip)
  flow.plan = plan
  flow.phrase = DeletePlan.phrase
  await flow.perform(client: client, clip: clip, episodes: [clip]) {
    Issue.record("A consumed plan cannot complete twice")
  }
  #expect(flow.shown && flow.needsReview && flow.plan == nil)
  #expect(flow.message.contains(plan.token) && flow.message.contains("清单"))
  #if os(macOS)
    try await render(action)
  #endif
}

@Test func deepReviewRequiresTheSameCurrentFile() throws {
  var item = Clip()
  item.id = UUID().uuidString
  item.path = "/video.mp4"
  let points: [DeepFinding] = [
    .init(kind: "冻结", seconds: 24, offsetMs: nil),
    .init(kind: "静音", seconds: -2, offsetMs: nil),
    .init(kind: "黑屏", seconds: 0, offsetMs: nil),
    .init(kind: "无效", seconds: .infinity, offsetMs: nil),
  ]
  func report(_ status: String, stale: Bool = false) -> DeepResult {
    DeepResult(id: item.id, path: item.path, status: status, stale: stale, findings: points)
  }
  let valid = report("done")
  #expect(valid.reviewPoints(for: item).map(\.seconds) == [0, 24])
  #expect(report("done", stale: true).reviewPoints(for: item).isEmpty)
  #expect(report("failed").reviewPoints(for: item).isEmpty)
  item.path = "/another.mp4"
  #expect(valid.reviewPoints(for: item).isEmpty)
  item.path = valid.path
  item.id = UUID().uuidString
  #expect(valid.reviewPoints(for: item).isEmpty)
}

@Test @MainActor func liveDeepReview() async throws {
  let env = ProcessInfo.processInfo.environment
  guard let address = env["MYMEDIA_M7_URL"], let library = env["MYMEDIA_M7_LIBRARY"],
    let clipID = env["MYMEDIA_M7_CLIP"], URL(string: address)?.host == "127.0.0.1"
  else { return }
  let client = PlaybackClient(address: address)
  var req = Mymedia_V1_CatalogRequest()
  req.libraryID = library
  let rows = try await StatusClient.client(address).catalog(request: req).items
  let clip = try #require(rows.first { $0.id == clipID })
  let result = try #require(try await client.deepResult(for: clip))
  let point = try #require(result.reviewPoints(for: clip).last { $0.kind == "冻结" })
  #expect(abs(point.seconds - 24) < 1)
  let model = PlayerModel.review(client, at: point.seconds)
  defer { model.close() }
  #expect(model.downloads == nil)
  await model.open(clip, mode: "direct", fromStart: true)
  let session = try #require(model.info, "播放失败 \(model.error)")
  #expect(model.current == point.seconds)
  for _ in 0..<80 {
    try await Task.sleep(for: .milliseconds(50))
    #if os(macOS)
    #endif
    model.tick()
    if model.current > point.seconds + 0.25 { break }
  }
  model.pause(true)
  #expect(model.current > point.seconds + 0.25 && model.current < point.seconds + 4)
  #expect(ProgressJournal.shared.pending(address).isEmpty)
  // The test process may exit before PlayerModel.close's asynchronous cleanup.
  await client.close(session.session)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func reviewAndCaptionPanelsReadCurrentVersion() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let id = try #require(env["MYMEDIA_ITEM"])
    let clip = try #require(try await client.clips([id]).first)
    #expect(try await client.deepResult(for: clip) == nil)
    try await render(NavigationStack { DeepReview(client: client, clip: clip, mode: "auto") })
    let alternate = try #require(env["MYMEDIA_ALT"])
    let cut = try #require(env["MYMEDIA_CUT"])
    let versions = try await client.clips([alternate, cut])
    try #require(versions.count == 2)
    for version in versions {
      let result = try #require(try await client.deepResult(for: version))
      let points = result.reviewPoints(for: version)
      if version.id == alternate {
        #expect(points.map(\.seconds) == [2, 3.5])
        #expect(points.first?.offsetMs == 80)
      } else {
        #expect(result.stale && points.isEmpty)
      }
      try await render(NavigationStack { DeepReview(client: client, clip: version, mode: "auto") })
    }
    try await render(Form { CaptionJobs(client: client, clip: clip, expanded: true) })
    var invalid = clip
    invalid.libraryID = ""
    await #expect(throws: URLError.self) { try await client.deepResult(for: invalid) }
    let review = PlayerModel.review(client, at: 24)
    #expect(review.reviewAt == 24 && review.downloads == nil)
    review.close()
  }
#endif
