import Foundation
import Testing

@testable import MyMediaKit

@Test func mirrorEpisodesHonorsCancellationEvenWhenNothingMatches() async throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let mirror = try LibraryMirror(directory: root)
  var clip = Clip()
  clip.workKey = "missing"
  clip.series = "星灯"
  #expect(try await mirror.episodes("a", relativeTo: clip).isEmpty)
  let read = Task {
    withUnsafeCurrentTask { $0?.cancel() }
    return try await mirror.episodes("a", relativeTo: clip)
  }
  await #expect(throws: CancellationError.self) { try await read.value }
}

@Test func mirrorSearchKeepsPageBoundariesAcrossIndexAndEpisodeBatches() async throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let mirror = try LibraryMirror(directory: root)
  for start in stride(from: 0, to: 300, by: 50) {
    var batch = mirrorBatch(start..<(start + 50), cursor: String(start), reset: start == 0)
    for index in batch.items.indices {
      let item = start + index
      batch.items[index].libraryID = item % 3 == 0 ? "films" : "shows"
      batch.items[index].series = "星灯"
      batch.items[index].workKey = "shared"
      batch.items[index].episode = String(item + 1)
    }
    try await mirror.apply(batch, server: "a", limit: 1 << 22)
  }
  let first = try await mirror.page("a", query: "星灯", offset: 98)
  let episodes = try await mirror.searchPage(
    "a", query: "星灯", library: "shows", group: "episode", offset: 145)
  #expect(first.count == 51 && first.first?.id == "item-98" && first.last?.id == "item-148")
  #expect(episodes.count == 51 && episodes.allSatisfy { $0.libraryID == "shows" })
  await mirror.prepareIndex("a")
  #expect(await mirror.isIndexed("a"))
  #expect(try await mirror.page("a", query: "星灯", offset: 98) == first)
  #expect(try await mirror.page("a", query: "星灯", offset: 299).map(\.id) == ["item-299"])
  #expect(try await mirror.page("a", query: "星灯", offset: 300).isEmpty)
  let scoped = try await mirror.searchPage(
    "a", query: "星灯", library: "shows", group: "episode", offset: 145)
  #expect(episodes == scoped)
  let grouped = try await mirror.searchPage(
    "a", query: "小明", library: nil, group: "person", offset: 0)
  #expect(grouped.map(\.id) == ["item-0", "item-1"])
  let all = try await mirror.episodes("a", relativeTo: #require(episodes.first))
  #expect(all.count == 200 && Set(all.map(\.id)).count == 200)
  #expect(all.allSatisfy { $0.libraryID == "shows" })
}
