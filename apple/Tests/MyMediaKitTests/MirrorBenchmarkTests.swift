import Darwin
import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_MIRROR_BENCH"] != nil))
  func mirrorLargeSnapshotAndReplay() async throws {
    let root = try #require(ProcessInfo.processInfo.environment["MYMEDIA_MIRROR_BENCH"])
    let directory = URL(filePath: root).appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let cache = try LibraryMirror(directory: directory)
    let limit = 512 << 20
    let server = "benchmark"
    var bytes = 0
    let start = Date()
    for offset in stride(from: 0, to: 100_000, by: 50) {
      var batch = mirrorBatch(offset..<(offset + 50), cursor: String(offset), reset: offset == 0)
      for index in batch.items.indices {
        batch.items[index].thumbnail = "/images/posters/\((offset + index) / 10)-480-q82-v1.webp"
      }
      batch.more = offset < 99950
      bytes += try batch.serializedData().count
      try await cache.apply(batch, server: server, limit: limit)
    }
    let duration = Date().timeIntervalSince(start)
    #expect(try await cache.status(server).count == 100_000)
    let read = Date()
    let first = try await cache.page(server, query: "", offset: 0)
    let deep = Date()
    let last = try await cache.page(server, query: "", offset: 99950)
    let replay = Date()
    #expect(first.first?.id == "item-0" && last.last?.id == "item-99999")
    var incremental = 0
    for offset in [0, 50] {
      var batch = mirrorBatch((offset + 1)..<(offset + 49), cursor: "delta-\(offset)")
      batch.items[0].title = "已更新\(offset)"
      batch.items.append(
        contentsOf: mirrorBatch((offset + 100_000)..<(offset + 100_001), cursor: "").items)
      batch.removed = ["item-\(offset)"]
      incremental += try batch.serializedData().count
      try await cache.apply(batch, server: server, limit: limit)
    }
    var usage = rusage()
    getrusage(RUSAGE_SELF, &usage)
    let firstTime = deep.timeIntervalSince(read)
    let deepTime = replay.timeIntervalSince(deep)
    print(
      "mirror snapshot=\(duration)s bytes=\(bytes) first=\(firstTime)s deep=\(deepTime)s"
    )
    print(
      "mirror replay=\(Date().timeIntervalSince(replay))s bytes=\(incremental) peak=\(usage.ru_maxrss)"
    )
    try await verifyIndex(directory, server: server)
  }
  private func verifyIndex(_ directory: URL, server: String) async throws {
    let restored = try LibraryMirror(directory: directory)
    #expect(try await restored.status(server).count == 100_000)
    let buildStart = ContinuousClock.now
    await restored.prepareIndex(server)
    #expect(await restored.isIndexed(server))
    let queryStart = ContinuousClock.now
    #expect(try await restored.page(server, query: "099999", offset: 0).first?.id == "item-99999")
    print(
      "mirror index=\(buildStart.duration(to: queryStart)) query=\(queryStart.duration(to: .now))")
    #expect(try await restored.page(server, query: "已更新", offset: 0).count == 2)
    #expect(try await restored.page(server, query: "000050", offset: 0).isEmpty)
    #expect(try await restored.page(server, query: "100050", offset: 0).first?.id == "item-100050")
  }
#endif
