import Foundation
import SwiftData
import SwiftProtobuf
import SwiftUI
import Testing

@testable import MyMediaKit

private func downloadClip(_ id: String, title: String = "远航") -> Clip {
  Clip.with {
    $0.id = id
    $0.title = title
    $0.path = id + ".mp4"
    $0.playable = true
  }
}

private func completed(_ row: OfflineCopy, in root: URL, bytes: Int = 2) throws {
  row.size = Int64(bytes)
  row.received = row.size
  row.playback = try SessionInfo.with {
    $0.session = "offline"
    $0.duration = 600
  }.serializedData()
  try Data(repeating: 1, count: bytes).write(to: row.file(in: root))
}

extension DownloadStore {
  fileprivate func matches(
    _ status: DownloadFilters.Transfer, viewing: DownloadFilters.Viewing = .all, term: String = "",
    order: DownloadFilters.Order = .priority,
    offset: Int = 0, selection: [String] = []
  ) async throws -> [String] {
    let filters = DownloadFilters(transfer: status, viewing: viewing, order: order)
    let query = DownloadsView.Query(
      address: "home", selection: selection, search: term, filters: filters)
    let page = DownloadsView.PageRequest(query: query, offset: offset, revision: revision)
    return try await downloadPage(page).map(\.item)
  }
}

@Test @MainActor func downloadQueryDistinguishesPlayablePausedRetryingAndBrokenFiles() async throws
{
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let watched = try store.entry("home", clip: downloadClip("1"))
  try completed(watched, in: root)
  watched.watched = true
  let partial = try store.entry("home", clip: downloadClip("2"))
  try completed(partial, in: root)
  partial.position = 120
  let pending = try store.entry("home", clip: downloadClip("3"))
  pending.queued = true
  let retry = try store.entry("home", clip: downloadClip("4"))
  retry.queued = true
  retry.problem = "等待自动重试"
  let paused = try store.entry("home", clip: downloadClip("5"))
  paused.size = 100
  paused.received = 21
  let failed = try store.entry("home", clip: downloadClip("6"))
  failed.problem = "下载失败"
  let missing = try store.entry("home", clip: downloadClip("7"))
  try completed(missing, in: root)
  try FileManager.default.removeItem(at: missing.file(in: root))
  let mismatch = try store.entry("home", clip: downloadClip("8"))
  try completed(mismatch, in: root)
  mismatch.metadata = watched.metadata
  let stale = try store.entry("home", clip: downloadClip("9"))
  try completed(stale, in: root)
  stale.playback = Data()
  _ = try store.entry("elsewhere", clip: downloadClip("0"))
  store.persist()
  #expect(try await store.matches(.playable) == ["1", "2"])
  #expect(try await store.matches(.playable, viewing: .unfinished) == ["2"])
  #expect(try await store.matches(.playable, viewing: .watched) == ["1"])
  #expect(try await store.matches(.queue) == ["3", "4"])
  #expect(try await store.matches(.paused) == ["5"])
  #expect(try await store.matches(.attention) == ["6", "7", "8", "9"])
  #expect(try await store.matches(.playable, term: "错") == [])
  #expect(try await store.matches(.all).count == 9)
}

@Test @MainActor func downloadQueryPaginatesOnlyAfterSearchAndFileValidation() async throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let elsewhere = try store.entry("elsewhere", clip: downloadClip("000"))
  try completed(elsewhere, in: root)
  let excluded = try store.entry("home", clip: downloadClip("000", title: "启程"))
  try completed(excluded, in: root)
  for index in 1...103 {
    let item = String(format: "%03d", index)
    let row = OfflineCopy(server: "home", clip: downloadClip(item))
    store.context.insert(row)
    if index.isMultiple(of: 2) {
      row.size = 5
      row.received = 5
    } else {
      try completed(row, in: root)
    }
  }
  store.persist()
  let first = try await store.matches(.playable, term: "  远航  ")
  #expect(first.count == 51 && first.first == "001" && first.last == "101")
  #expect(try await store.matches(.playable, term: "远航", offset: 50) == ["101", "103"])
  #expect(try await store.matches(.attention, offset: 50) == ["102"])
  #expect(try await store.matches(.all, term: "远航", offset: 100) == ["101", "102", "103"])
}

@Test @MainActor func downloadQueryPreservesPriorityAndIgnoresFiltersForFocusedBatches()
  async throws
{
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let small = try store.entry("home", clip: downloadClip("1", title: "B"))
  small.size = 1
  small.priority = 1
  let large = try store.entry("home", clip: downloadClip("2", title: "C"))
  large.size = 100
  let first = try store.entry("home", clip: downloadClip("3", title: "A"))
  first.size = 100
  store.persist()
  #expect(try await store.matches(.all) == ["1", "3", "2"])
  #expect(try await store.matches(.paused, order: .title) == ["3", "1", "2"])
  #expect(try await store.matches(.paused, order: .largest) == ["3", "2", "1"])
  let batch = try await store.matches(
    .playable, viewing: .watched, term: "错", order: .largest, selection: ["2", "1", "missing"])
  #expect(batch == ["1", "2"])
  #expect(small.priority == 1 && !small.queued)
}

#if os(macOS)
  @Test @MainActor func downloadQueryRendersFilteredResultsAndEmptyState() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    let client = PlaybackClient(address: "file:///offline")
    let names = ["潮汐来信", "夏日末班车", "群星之间", "山城纪事", "凌晨四点的海", "晴空航线"]
    for (index, title) in names.enumerated() {
      let row = try store.entry(client.address, clip: downloadClip(String(index), title: title))
      row.size = Int64(7 - index) * 530_000_000
      row.received = row.size * Int64(index + 1) / 7
    }
    store.persist()
    let screen = DownloadsView(
      client: client, store: store, filters: DownloadFilters(transfer: .paused, order: .largest))
    try await render(
      screen, snapshot: ProcessInfo.processInfo.environment["MYMEDIA_DOWNLOAD_QUERY_PROOF"])
    try await render(
      DownloadsView(client: client, store: store, filters: DownloadFilters(transfer: .playable))
        .frame(width: 380, height: 300))
    try await render(
      DownloadEmptyState(
        search: .constant(""), filters: .constant(DownloadFilters()), loading: true))
    #expect(store.message.isEmpty)
  }
#endif
