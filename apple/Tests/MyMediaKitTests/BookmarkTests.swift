import Foundation
import Testing

@testable import MyMediaKit

@Test func segmentLoopRequiresOrderedFiniteBounds() {
  var segment = SegmentLoop()
  segment.begin(.nan)
  segment.finish(30)
  #expect(segment.start == nil)
  segment.begin(2)
  segment.finish(2.2)
  #expect(segment.end == nil)
  segment.finish(6)
  #expect(segment.rewind(at: 5.9, ended: false) == nil)
  #expect(segment.rewind(at: 6, ended: false) == 2)
  #expect(segment.rewind(at: 5.9, ended: true) == 2)
  segment.begin(8)
  #expect(segment.rewind(at: 12, ended: false) == nil)
}

@Test @MainActor func pendingBookmarkSurvivesRestartAndReplaysOnce() async throws {
  let suite = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: suite))
  defer { storage.removePersistentDomain(forName: suite) }
  let journal = BookmarkJournal(storage: storage)
  var request = WatchRequest()
  request.action = "saveBookmark"
  request.bookmark.id = UUID().uuidString
  request.bookmark.itemID = "movie"
  request.bookmark.note = "测试"
  try journal.record(request, address: "home")
  await journal.replay("home") { _ in throw URLError(.notConnectedToInternet) }
  let reopened = BookmarkJournal(storage: storage)
  #expect(reopened.changes("home", item: "movie") == [request])
  #expect(reopened.changes("other").isEmpty)
  #expect(reopened.changes("home", item: "other").isEmpty)
  var sent: [WatchRequest] = []
  for _ in 0..<2 {
    await reopened.replay("home") { sent.append($0) }
  }
  #expect(sent == [request])
  #expect(reopened.pending("home").isEmpty)
  try reopened.record(request, address: "home")
  var second = request
  second.bookmark.id = UUID().uuidString
  try reopened.record(second, address: "home")
  var attempts = 0
  await reopened.replay("home") { current in
    attempts += 1
    for key in reopened.pending("home").keys {
      reopened.discard(key, address: "home")
    }
    #expect(reopened.changes("home") == [current])
  }
  #expect(attempts == 1 && reopened.changes("home").isEmpty)
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_ITEM"] != nil))
@MainActor func bookmarkCrossDeviceReplay() async throws {
  let env = ProcessInfo.processInfo.environment
  let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
  let item = try #require(env["MYMEDIA_ITEM"])
  let other = try #require(env["MYMEDIA_ALT"])
  let cut = try #require(env["MYMEDIA_CUT"])
  let store = BookmarkStore()
  var mark = VideoMark()
  mark.id = UUID().uuidString.lowercased()
  mark.itemID = item
  mark.start = 2
  mark.end = 6
  mark.name = "书签同步"
  await store.save(mark, client: client, item: item)
  #expect(store.pending.isEmpty)
  let peer = BookmarkStore()
  await peer.load(client, item: other)
  var remote = try #require(peer.rows.first(where: { $0.id == mark.id }))
  #expect(remote.name == mark.name && remote.revision == 1)
  remote.note = "第二台设备"
  await peer.save(remote, client: client, item: other)
  let latest = try #require(peer.rows.first(where: { $0.id == mark.id }))
  #expect(latest.note == remote.note && latest.revision == 2)
  let stale = try #require(store.rows.first(where: { $0.id == mark.id }))
  await store.save(stale, client: client, item: item, remove: true)
  #expect(store.pending.contains { $0.bookmark.id == mark.id })
  #expect(store.rows.contains { $0.id == mark.id && $0.revision == 2 })
  BookmarkJournal.shared.discard(mark.id, address: client.address)
  await store.load(client, item: cut)
  #expect(!store.rows.contains(where: { $0.id == mark.id }))
  await peer.save(latest, client: client, item: other, remove: true)
  #expect(!peer.rows.contains(where: { $0.id == mark.id }))
}

@Test @MainActor func bookmarkReplayPreservesCachedMarksAcrossVersions() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let journal = BookmarkJournal(storage: storage)
  var first = VideoMark()
  first.id = "first"
  first.itemID = "movie"
  first.revision = 1
  var second = first
  second.id = "second"
  var other = first
  other.id = "other"
  other.itemID = "other-movie"
  journal.cache([first, second, other], address: "nas", item: "")
  // Another file of the same cut can return the original file's bookmarks.
  journal.cache([first, second], address: "nas", item: "alternate")
  var request = WatchRequest()
  request.action = "saveBookmark"
  request.bookmark = first
  request.bookmark.note = "离线编辑"
  try journal.record(request, address: "nas")
  #expect(journal.cached("nas", item: "alternate") == [request.bookmark, second])
  #expect(journal.cached("nas", item: "other-movie") == [other])
  await journal.replay("nas") { _ in }
  let reopened = BookmarkJournal(storage: storage)
  request.bookmark.revision += 1
  #expect(reopened.cached("nas", item: "movie") == [request.bookmark, second])
  #expect(reopened.cached("nas", item: "alternate") == [request.bookmark, second])
  request.action = "deleteBookmark"
  try reopened.record(request, address: "nas")
  #expect(reopened.cached("nas", item: "alternate") == [second])
  await reopened.replay("nas") { _ in }
  #expect(reopened.cached("nas", item: "movie") == [second])
  #expect(reopened.cached("nas", item: "") == [second, other])
}

@Test @MainActor func cachedBookmarksSurviveEditsAndConflictingCopies() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  var mark = VideoMark()
  mark.id = UUID().uuidString.lowercased()
  mark.itemID = "movie"
  mark.name = "原始"
  mark.revision = 2
  let journal = BookmarkJournal(storage: storage)
  journal.cache([mark], address: "nas", item: "")
  var request = WatchRequest()
  request.action = "saveBookmark"
  request.bookmark = mark
  request.bookmark.name = "编辑中"
  try journal.record(request, address: "nas")
  request.bookmark.name = "本机修改"
  try journal.record(request, address: "nas")
  let reopened = BookmarkJournal(storage: storage)
  #expect(reopened.cached("other", item: "").isEmpty)
  #expect(reopened.cached("nas", item: "movie") == [request.bookmark])
  try reopened.duplicate(request, address: "nas")
  let copy = try #require(reopened.changes("nas").first)
  #expect(copy.bookmark.id != mark.id && copy.bookmark.revision == 0)
  #expect(reopened.cached("nas", item: "") == [copy.bookmark, mark])
  await reopened.replay("nas") { _ in }
  let saved = try #require(reopened.cached("nas", item: "").first)
  #expect(saved.revision == 1 && saved.name == "本机修改")
  request.action = "deleteBookmark"
  request.bookmark = saved
  try reopened.record(request, address: "nas")
  await reopened.replay("nas") { _ in }
  #expect(reopened.cached("nas", item: "") == [mark])
}

#if os(macOS)
  @Test @MainActor func offlineBookmarkLibraryShowsCachedAndUnsentRows() async throws {
    let address = "file:///offline-" + UUID().uuidString
    let client = PlaybackClient(address: address)
    let journal = BookmarkJournal.shared
    defer {
      UserDefaults.standard.removeObject(forKey: "MyMedia.bookmarks.pending." + address)
      UserDefaults.standard.removeObject(forKey: "MyMedia.bookmarks.cache." + address)
    }
    var existing = VideoMark()
    existing.id = UUID().uuidString
    existing.itemID = UUID().uuidString
    existing.title = "已缓存"
    existing.start = 11
    existing.revision = 2
    journal.cache([existing], address: address, item: "")
    var change = WatchRequest()
    change.action = "saveBookmark"
    change.bookmark = existing
    change.bookmark.id = UUID().uuidString
    change.bookmark.revision = 0
    change.bookmark.name = "离线新增"
    change.bookmark.note = "等待重连"
    try journal.record(change, address: address)
    try await render(BookmarkLibrary(client: client))
    let store = BookmarkStore()
    await store.load(client)
    #expect(store.rows == [change.bookmark, existing])
    #expect(store.pending == [change])
    #expect(!store.error.isEmpty)
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"] != nil))
  @MainActor func replayBookmarkAtDoubleSpeed() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"])
    let mpv = try #require(MPV(muted: true))
    let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
    let start = ContinuousClock.now
    model.mpv = mpv
    var info = SessionInfo()
    info.duration = 15
    model.info = info
    try mpv.load(URL(fileURLWithPath: path), start: 0)

    func awaitPosition(_ range: Range<Double>) async throws {
      for _ in 0..<150 {
        model.draw()
        if model.image != nil, range.contains(mpv.number("time-pos")) { return }
        try await Task.sleep(for: .milliseconds(20))
      }
      throw URLError(.timedOut)
    }

    try await awaitPosition(0..<3)
    model.setRate(2)
    model.pause(false)
    var mark = VideoMark()
    mark.start = 5
    mark.end = 6
    model.seekToBookmark(mark)
    #expect(mpv.number("speed") == 2)
    // Advance the model clock only at B. No server or progress journal is needed.
    for round in 1...2 {
      try await awaitPosition(5..<6)
      try await awaitPosition(6..<7)
      model.tick(now: start.advanced(by: .seconds(round)))
      try #require(model.current == 5)
    }
    try await awaitPosition(5..<6)
    mark.start = 10
    mark.end = 0
    model.seekToBookmark(mark)
    try await awaitPosition(10..<12)
    #expect(model.loop.start == nil && model.loop.end == nil)
  }
#endif
