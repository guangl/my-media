import Foundation
import Testing

@testable import MyMediaKit

private func mirrorBatch(_ range: Range<Int>, cursor: String, reset: Bool = false) -> LibraryDelta {
  var batch = LibraryDelta()
  batch.reset = reset
  batch.cursor = cursor
  batch.items = range.map { index in
    var clip = Clip()
    clip.id = "item-\(index)"
    clip.title = String(format: "剧集 %06d", index)
    clip.fields = [
      .with {
        $0.key = "actors"
        $0.value = "小明"
      }
    ]
    return clip
  }
  return batch
}

@Test func mirrorReopensAppliesDeltasAndPreservesOtherServers() async throws {
  let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let limit = 1 << 20
  let first = mirrorBatch(0..<50, cursor: "first", reset: true)
  do {
    let cache = try LibraryMirror(directory: directory)
    for server in ["a", "b"] { try await cache.apply(first, server: server, limit: limit) }
  }
  let cache = try LibraryMirror(directory: directory)
  let state = try await cache.status("a")
  #expect(state.cursor == "first" && state.count == 50)
  let next = mirrorBatch(50..<60, cursor: "next")
  do {
    try await cache.apply(next, server: "a", limit: state.size)
    Issue.record("超出容量时未中止")
  } catch URLError.dataLengthExceedsMaximum {}
  #expect(try await cache.status("a") == state)
  try await cache.apply(next, server: "a", limit: limit)
  #expect(try await cache.page("a", query: "小明", offset: 0).count == 51)
  #expect(try await cache.page("a", query: "", offset: 50).count == 10)
  var delta = mirrorBatch(1..<2, cursor: "third")
  delta.items[0].title = "星河"
  delta.removed = ["item-0"]
  for _ in 0..<2 { try await cache.apply(delta, server: "a", limit: limit) }
  #expect(try await cache.status("a").count == 59)
  #expect(try await cache.page("a", query: "星河", offset: 0).first?.id == "item-1")
  #expect(try await cache.page("a", query: "000000", offset: 0).isEmpty)
  try await cache.apply(first, server: "a", limit: limit)
  #expect(try await cache.status("a") == state)
  try await cache.clear("a")
  #expect(try await cache.status("a").count == 0)
  #expect(try await cache.page("a", query: "", offset: 0).isEmpty)
  #expect(try await cache.status("b") == state)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func serverLibrarySnapshotSurvivesDisconnection() async throws {
    let env = ProcessInfo.processInfo.environment
    let server = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let cache = try LibraryMirror(directory: directory)
    for _ in 0..<2 { try await cache.sync(server, limit: 1 << 20) }
    let rows = try await cache.page(server, query: "Orbit", offset: 0)
    #expect(rows.contains { $0.id == env["MYMEDIA_ITEM"] })
    let client = PlaybackClient(address: server)
    try await render(CachedLibrary(client: client, mirror: cache))
    try await render(CachedEntry(client: client, clip: try #require(rows.first)))
    let restored = try LibraryMirror(directory: directory)
    #expect(try await restored.page(server, query: "Orbit", offset: 0) == rows)
  }
#endif
