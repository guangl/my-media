import Foundation
import SwiftData
import SwiftProtobuf
import SwiftUI
import Testing

@testable import MyMediaKit

@MainActor struct DownloadFilterTests {
  private func copy(_ id: String, title: String = "潮汐来信", server: String = "home") -> OfflineCopy {
    let clip = Clip.with {
      $0.id = id
      $0.path = id + ".mp4"
      $0.title = title
    }
    return OfflineCopy(server: server, clip: clip)
  }

  @Test func combinesSearchTransferAndProgressAcrossPages() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    for index in 1...105 {
      let row = copy(String(index))
      row.size = Int64(index)
      row.position = 8
      row.watched = index > 51
      store.context.insert(row)
    }
    for row in [copy("server", server: "other"), copy("title", title: "夜航"), copy("queued")] {
      row.size = 500
      row.position = 10
      row.queued = row.item == "queued"
      store.context.insert(row)
    }
    try store.context.save()
    var filters = DownloadFilters(transfer: .paused, viewing: .watching, order: .largest)
    #expect(filters.summary == "已暂停 · 观看中 · 大文件在前")
    let first = try await store.filteredRows(
      "home", search: " 潮汐 ", lookAhead: true, filters: filters)
    #expect(first.map(\.size) == (1...51).reversed().map(Int64.init))
    let page = DownloadsView.visiblePage(first, at: 0)
    #expect(page.rows.count == 50 && page.more)
    let last = try await store.filteredRows("home", search: "潮汐", offset: 50, filters: filters)
    #expect(last.map(\.item) == ["1"])
    let selected = try await store.filteredRows(
      "home", selection: ["title", "queued", "52", "1"], filters: filters)
    #expect(selected.map(\.item) == ["title", "1"])
    filters.viewing = .watched
    #expect(
      try await store.filteredRows("home", offset: 50, filters: filters).map(\.size) == [
        55, 54, 53, 52,
      ])
    filters.viewing = .unwatched
    #expect(try await store.filteredRows("home", filters: filters).isEmpty)
  }

  @Test func countsOnlyVerifiedLocalFilesTowardOffsetAndLookAhead() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    let info = try SessionInfo.with {
      $0.session = "saved"
      $0.duration = 90
    }.serializedData()
    for index in 1...104 {
      let row = copy(String(index))
      row.size = Int64(index)
      row.received = row.size
      row.playback = info
      store.context.insert(row)
      if index.isMultiple(of: 2) {
        try Data(repeating: 1, count: index).write(to: row.file(in: root))
      }
      if index == 102 { row.metadata = Data() }
    }
    try store.context.save()
    var filters = DownloadFilters(transfer: .playable, viewing: .unwatched, order: .largest)
    let first = try await store.filteredRows("home", lookAhead: true, filters: filters)
    #expect(first.count == 51)
    #expect(first.prefix(2).map(\.size) == [104, 100])
    let last = try await store.filteredRows("home", offset: 50, filters: filters)
    #expect(last.map(\.size) == [2])
    let file = try #require(last.first).file(in: root)
    try Data([0]).write(to: file)
    let after = try await store.filteredRows("home", offset: 50, filters: filters)
    #expect(DownloadsView.visiblePage(after, at: 50).offset == 0)
    #expect(try await store.filteredRows("home", lookAhead: true, filters: filters).count == 50)
    filters.transfer = .unavailable
    #expect(
      try await store.filteredRows("home", offset: 50, filters: filters).map(\.size) == [
        5, 3, 2, 1,
      ])
  }

  @Test func separatesRetriesFromQueuedAndPausedCopiesAndKeepsDefaultPriority() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    let rows = ["a", "b", "c", "d"].map { copy($0) }
    for row in rows { store.context.insert(row) }
    rows[1].queued = true
    rows[2].problem = "失败"
    rows[3].queued = true
    rows[3].problem = "等待重试"
    rows[3].priority = 1
    try store.context.save()
    #expect(try await store.filteredRows("home").map(\.item) == ["d", "a", "b", "c"])
    #expect(
      try await store.filteredRows("home", filters: .init(transfer: .queued)).map(\.item) == ["b"])
    #expect(
      try await store.filteredRows("home", filters: .init(transfer: .paused)).map(\.item) == ["a"])
    let problems = DownloadFilters(transfer: .failed, order: .title)
    #expect(try await store.filteredRows("home", filters: problems).map(\.item) == ["c", "d"])
    store.pause(rows[3])
    #expect(try await store.filteredRows("home", filters: problems).map(\.item) == ["c"])
    #expect(DownloadFilters().summary.isEmpty)
  }

  #if os(macOS)
    @Test func rendersFilteredPanelAndEmptyResults() async throws {
      let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: root) }
      let store = try DownloadStore(directory: root)
      let client = PlaybackClient(address: "home")
      for (index, title) in ["潮汐来信", "夜航", "穿过群山"].enumerated() {
        let row = copy(String(index), title: title)
        row.size = Int64((index + 1) * 500_000_000)
        row.received = 300_000_000
        store.context.insert(row)
      }
      try store.context.save()
      let filters = DownloadFilters(transfer: .paused, viewing: .unwatched, order: .largest)
      try await render(
        DownloadsView(client: client, store: store, filters: filters)
          .frame(width: 540, height: 600),
        snapshot: ProcessInfo.processInfo.environment["MYMEDIA_DOWNLOAD_FILTER_PROOF"])
      try await render(
        DownloadsView(client: client, store: store, filters: .init(transfer: .playable))
          .frame(width: 380, height: 320))
    }
  #endif
}
