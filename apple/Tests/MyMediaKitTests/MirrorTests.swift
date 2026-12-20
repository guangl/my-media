import Connect
import Darwin
import Foundation
import SwiftUI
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
  #expect(try await cache.cachedItem("a", id: "item-0")?.title == "剧集 000000")
  #expect(try await cache.cachedItem("unrelated", id: "item-0") == nil)
  #expect(
    try await cache.searchPage("a", query: "小明", library: nil, group: "person", offset: 0).count
      == 50)
  #expect(
    try await cache.searchPage("a", query: "小明", library: nil, group: "character", offset: 0)
      .isEmpty)
  #expect(
    try await cache.searchPage("a", query: "小明", library: "other", group: "work", offset: 0).isEmpty
  )
  let next = mirrorBatch(50..<60, cursor: "next")
  do {
    try await cache.apply(next, server: "a", limit: state.size)
    Issue.record("超出容量时未中止")
  } catch URLError.dataLengthExceedsMaximum {}
  #expect(try await cache.status("a") == state)
  try await cache.apply(next, server: "a", limit: limit)
  await cache.prepareIndex("a")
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

@Test func mirrorImagesRespectBudgetReferencesAndRecovery() async throws {
  let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let pixel = try #require(
    Data(
      base64Encoded:
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    ))
  let server = "http://localhost"
  let poster = "/images/posters/example.webp"
  let backdrop = "https://image.tmdb.org/t/p/w500/bg.jpg"
  var first = mirrorBatch(0..<2, cursor: "first", reset: true)
  for index in first.items.indices {
    first.items[index].thumbnail = poster
    first.items[index].fields.append(
      .with {
        $0.key = "backdrop"
        $0.value = backdrop
      })
  }
  do {
    let cache = try LibraryMirror(directory: directory)
    try await cache.apply(first, server: server, limit: 1 << 20)
    try await cache.fillImages(server, limit: pixel.count) { _ in pixel }
    #expect(try await cache.status(server).imageCount == 1)
  }
  let cache = try LibraryMirror(directory: directory)
  try await cache.fillImages(server, limit: 1 << 20) { _ in pixel }
  #expect(try await cache.status(server).imageBytes == pixel.count * 2)
  #expect(try await cache.image(server, path: poster) == pixel)
  #expect(try await cache.image("other", path: poster) == nil)
  for index in 0..<2 {
    var delta = mirrorBatch(0..<0, cursor: "del-\(index)")
    delta.removed = ["item-\(index)"]
    try await cache.apply(delta, server: server, limit: 1 << 20)
    #expect(try await cache.status(server).imageCount == (index == 0 ? 2 : 0))
  }
  try await cache.apply(first, server: server, limit: 1 << 20)
  try await cache.fillImages(server, limit: 1 << 20) { _ in pixel }
  try await cache.clear(server)
  #expect(try await cache.image(server, path: backdrop) == nil)
}

@Test func mirrorRebuildKeepsExistingSnapshotUntilFirstValidBatch() async throws {
  let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let cache = try LibraryMirror(directory: directory)
  let limit = 1 << 20
  let first = mirrorBatch(0..<2, cursor: "old", reset: true)
  try await cache.apply(first, server: "a", limit: limit)
  let original = try await cache.status("a")
  do {
    try await cache.sync("a", limit: limit, rebuild: true) { cursor in
      #expect(cursor.isEmpty)
      throw URLError(.notConnectedToInternet)
    }
    Issue.record("断网时重建不应成功")
  } catch URLError.notConnectedToInternet {}
  do {
    try await cache.sync("a", limit: limit, rebuild: true) { _ in
      mirrorBatch(2..<3, cursor: "invalid")
    }
    Issue.record("重建不应接受增量批次作为首批")
  } catch URLError.badServerResponse {}
  let replacement = mirrorBatch(2..<3, cursor: "new", reset: true)
  do {
    try await cache.sync("a", limit: 1, rebuild: true) { _ in replacement }
    Issue.record("首批超限时重建不应成功")
  } catch URLError.dataLengthExceedsMaximum {}
  #expect(try await cache.status("a") == original)
  #expect(try await cache.page("a", query: "", offset: 0) == first.items)
  try await cache.sync("a", limit: limit, rebuild: true) { cursor in
    if cursor.isEmpty { return replacement }
    #expect(cursor == "new")
    return mirrorBatch(0..<0, cursor: cursor)
  }
  #expect(try await cache.page("a", query: "", offset: 0) == replacement.items)
  #expect(try await cache.status("a").cursor == "new")
}

@Test func mirrorReplaysChangesBeforeReturningFromSnapshot() async throws {
  let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let cache = try LibraryMirror(directory: directory)
  try await cache.sync("a", limit: 1 << 20) { cursor in
    switch cursor {
    case "": return mirrorBatch(0..<2, cursor: "watermark", reset: true)
    case "watermark":
      var delta = mirrorBatch(2..<3, cursor: "next")
      delta.removed = ["item-0"]
      return delta
    default: throw URLError(.badServerResponse)
    }
  }
  #expect(try await cache.status("a").cursor == "next")
  #expect(try await cache.page("a", query: "", offset: 0).map(\.id) == ["item-1", "item-2"])
}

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

@Test @MainActor func offlineMarksAreDurableAndPreserveNewerChanges() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let journal = OfflineMarks(storage: storage)
  journal.record("nas", item: "first", watched: true)
  await journal.replay("nas") { _ in throw URLError(.networkConnectionLost) }
  let restored = OfflineMarks(storage: storage)
  #expect(restored.value("other", item: "first") == nil)
  var sent = [Bool]()
  await restored.replay("nas") { request in
    #expect(request.action == "mark" && request.scope == "item" && request.offlineStarted > 0)
    sent.append(request.watched)
    if request.watched { restored.record("nas", item: "first", watched: false) }
  }
  #expect(sent == [true, false])
  #expect(OfflineMarks(storage: storage).value("nas", item: "first") == nil)
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let cache = try LibraryMirror(directory: root)
  let batch = mirrorBatch(0..<2, cursor: "first", reset: true)
  try await cache.apply(batch, server: "nas", limit: 1 << 20)
  try await cache.progress("nas", item: "item-0", watched: true, position: 0)
  #expect(await cache.allocatedBytes() > 0)
  let reopened = try LibraryMirror(directory: root)
  let rows = try await reopened.page("nas", query: "", offset: 0)
  #expect(rows.first?.progress.watched == true && rows.last?.progress.watched == false)
  #expect(try await reopened.status("nas").cursor == "first")
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_APPLE_COVERAGE"] != nil))
  @MainActor func offlineMarkReplayAgainstSupersededAndRemovedItems() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let item = try #require(env["MYMEDIA_ITEM"])
    let client = PlaybackClient(address: address)
    let name = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: name))
    defer { storage.removePersistentDomain(forName: name) }
    let removed = UUID().uuidString
    let journal = OfflineMarks(storage: storage)
    journal.record(address, item: removed, watched: true)
    await journal.flush(client)
    #expect(journal.value(address, item: removed) == nil)
    #expect(journal.warnings[address + removed]?.contains("已移除") == true)
    let original = try #require(try await client.clips([item]).first)
    if original.progress.position > 0 || original.progress.watched {
      let old = PendingMark(watched: !original.progress.watched, timestamp: 1)
      storage.set(try JSONEncoder().encode([address: [item: old]]), forKey: "MyMedia.offlineMarks")
      let restored = OfflineMarks(storage: storage)
      await restored.flush(client)
      #expect(restored.value(address, item: item) == nil)
      #expect(restored.resolved[address + item] != nil)
    }
    try await render(OfflineMarkButton(client: client, clip: original))
  }
#endif

@Test @MainActor func offlineBulkMarksFreezeExactWorkAndScope() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let mirror = try LibraryMirror(directory: root)
  var batch = mirrorBatch(0..<5, cursor: "a", reset: true)
  for index in batch.items.indices {
    batch.items[index].libraryID = "shows"
    batch.items[index].series = "同名剧"
    batch.items[index].season = index == 0 ? "1" : "2"
    batch.items[index].episode = String(index + 1)
    batch.items[index].workKey = index == 4 ? "remake" : "original"
  }
  let clip = batch.items[2]
  try await mirror.apply(batch, server: "a", limit: 1 << 20)
  let rows = try await mirror.episodes("a", relativeTo: clip)
  #expect(rows.count == 4)
  #expect(try await mirror.episodes("b", relativeTo: clip).isEmpty)
  #expect(rows.filter { OfflineScope.season.includes($0, relativeTo: clip) }.count == 3)
  let earlier = rows.filter { OfflineScope.before.includes($0, relativeTo: clip) }
  #expect(earlier.map(\.id) == ["item-0", "item-1"])
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  OfflineMarks(storage: storage).record("a", items: Set(earlier.map(\.id)), watched: true)
  try await mirror.clear("a")
  let restored = OfflineMarks(storage: storage)
  var times = [String: Double]()
  await restored.replay("a") {
    times[$0.itemID] = $0.offlineStarted
    #expect($0.watched && $0.scope == "item")
  }
  #expect(times.count == 2 && times["item-0"] == times["item-1"])
}

#if os(macOS)
  @Test @MainActor func rejectedProgressReviewProtectsNewerCheckpoints() async throws {
    let address = "file:///offline-" + UUID().uuidString
    let client = PlaybackClient(address: address)
    let journal = ProgressJournal.shared
    defer { UserDefaults.standard.removeObject(forKey: "MyMedia.pending." + address) }
    var request = WatchRequest()
    request.action = "progress"
    request.session = UUID().uuidString
    request.itemID = UUID().uuidString
    request.position = 24
    request.sequence = 1
    request.offlineStarted = 1_700_000_000
    journal.record(request, for: address)
    await journal.replay(address) { _ in throw ConnectError(code: .invalidArgument, message: nil) }
    let original = try #require(journal.pending(address)[request.session])
    try await render(RejectedProgress(client: client))
    request.sequence = 2
    request.position = 47
    journal.record(request, for: address)
    await journal.replay(address) { _ in throw ConnectError(code: .invalidArgument, message: nil) }
    journal.discardRejected(address, session: request.session, matching: original)
    let latest = try #require(journal.pending(address)[request.session])
    #expect(try WatchRequest(serializedBytes: latest).position == 47)
    journal.discardRejected(address, session: request.session, matching: latest)
    #expect(journal.pending(address).isEmpty)
    await journal.retry(client)
    #expect(journal.rejected[address] == nil)
    try await render(RejectedProgress(client: client))
    var clip = Clip()
    clip.id = request.itemID
    clip.workKey = "series"
    clip.episode = "2"
    clip.season = "1"
    try await render(OfflineMarkButton(client: client, clip: clip))
  }
#endif

#if os(macOS)
  @Test @MainActor func previewOfflineMarksUsesCachedEpisodeWhenServerIsMissing() async throws {
    let client = PlaybackClient(address: "file:///offline/" + UUID().uuidString)
    var row = Clip()
    row.id = UUID().uuidString
    row.libraryID = UUID().uuidString
    row.series = "群岛"
    row.workKey = "islands"
    row.season = "1"
    row.episode = "2"
    row.path = "Islands.S01E02.mkv"
    try await render(OfflineMarkButton(client: client, clip: row))
    try await render(BatchMarks(client: client, clip: row))
    #expect(OfflineMarks.shared.value(client.address, item: row.id) == nil)
  }
#endif

@Test func localIndexNarrowsSearchWithoutCrossingServers() {
  var index = MirrorSearchIndex(server: "a", count: 33000)
  for n in 0..<33000 {
    index.append(String(n), terms: n == 32515 ? "小明与Ｃafé" : "影片 \(n)")
  }
  #expect(index.candidates(server: "a", query: "小明")?.contains("32515") == true)
  #expect(index.candidates(server: "a", query: "cafe")?.contains("32515") == true)
  #expect(index.candidates(server: "b", query: "小明") == nil)
  #expect(index.candidates(server: "a", query: "小") == nil)
  #expect(index.candidates(server: "a", query: "影片") == nil)
}

#if os(macOS)
  @Test func macUpdateComparesTheInstalledClientIndependently() {
    #expect(MacRelease(state: "current", tag: "v1.10.0").message(installed: "1.9.0").contains("发现"))
    #expect(
      MacRelease(state: "available", tag: "v1.1.0").message(installed: "1.2.0").contains("最新"))
    #expect(MacRelease(state: "disabled", tag: nil).message(installed: "1.1.0").contains("未开启"))
  }
#endif

#if os(macOS)
  @Test @MainActor func mirrorResultsRenderWithoutServer() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let mirror = try LibraryMirror(directory: root)
    let client = PlaybackClient(address: "file:///unreachable")
    for n in 0..<4 {
      try await mirror.apply(
        mirrorBatch((50 * n)..<(50 * n + 50), cursor: String(n), reset: n == 0),
        server: client.address, limit: 1 << 22)
    }
    #expect(try await mirror.status(client.address).count == 200)
    let before = try await mirror.page(client.address, query: "小明", offset: 150)
    #expect(before.count == 50)
    await mirror.prepareIndex(client.address)
    #expect(await mirror.isIndexed(client.address))
    #expect(
      try await mirror.page(client.address, query: "000199", offset: 0).first?.id == "item-199")
    #expect(try await mirror.page(client.address, query: "小明", offset: 150).count == 50)
    try await render(
      NavigationStack {
        MirrorResults(client: client, mirror: mirror, term: "小明", reconnect: {}).frame(
          width: 450, height: 380)
      })
  }
#endif
