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
