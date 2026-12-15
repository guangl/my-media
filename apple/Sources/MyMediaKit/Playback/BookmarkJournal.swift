import Connect
import Foundation
import SwiftProtobuf

// A queued change keeps its original revision and UUID until acknowledged.
// Never overwrite a remote edit just because this device reconnected later.
@MainActor
final class BookmarkJournal {
  static let shared = BookmarkJournal()
  private let storage: UserDefaults
  private var sending = Set<String>()
  private var inFlight: [String: String] = [:]

  init(storage: UserDefaults = .standard) { self.storage = storage }

  private func key(_ address: String) -> String { "MyMedia.bookmarks.pending." + address }

  func pending(_ address: String) -> [String: Data] {
    storage.dictionary(forKey: key(address)) as? [String: Data] ?? [:]
  }

  func record(_ request: WatchRequest, address: String) throws {
    var items = pending(address)
    let id = request.bookmark.id
    guard !id.isEmpty, inFlight[address] != id else { throw URLError(.resourceUnavailable) }
    if let previous = items[id] {
      let old = try WatchRequest(serializedBytes: previous)
      guard old.bookmark.revision == request.bookmark.revision,
        old.bookmark.itemID == request.bookmark.itemID,
        old.action == "saveBookmark", request.action == "saveBookmark"
      else { throw URLError(.resourceUnavailable) }
    }
    items[id] = try request.serializedData()
    storage.set(items, forKey: key(address))
  }

  func duplicate(_ request: WatchRequest, address: String) throws {
    let id = request.bookmark.id
    var items = pending(address)
    guard request.action == "saveBookmark", inFlight[address] != id,
      let bytes = items[id], try WatchRequest(serializedBytes: bytes) == request
    else { throw URLError(.resourceUnavailable) }
    var copy = request
    copy.bookmark.id = UUID().uuidString.lowercased()
    copy.bookmark.revision = 0
    items[copy.bookmark.id] = try copy.serializedData()
    items[id] = nil
    storage.set(items, forKey: key(address))
  }

  private func cacheKey(_ address: String) -> String { "MyMedia.bookmarks.cache." + address }

  func cache(_ marks: [VideoMark], address: String, item: String) {
    var pages = storage.dictionary(forKey: cacheKey(address)) as? [String: [Data]] ?? [:]
    pages[item] = marks.compactMap { try? $0.serializedData() }
    storage.set(pages, forKey: cacheKey(address))
  }

  func cached(_ address: String, item: String) -> [VideoMark] {
    let pages = storage.dictionary(forKey: cacheKey(address)) as? [String: [Data]] ?? [:]
    let bytes = pages[item] ?? (pages[""] ?? [])
    var rows = bytes.compactMap { try? VideoMark(serializedBytes: $0) }
      .filter { pages[item] != nil || $0.itemID == item }
    // A cached cut can include marks owned by another file of the same cut.
    let visible = Set(rows.map { $0.id.lowercased() })
    for change in changes(address) {
      let id = change.bookmark.id.lowercased()
      guard item.isEmpty || change.bookmark.itemID == item || visible.contains(id) else { continue }
      rows.removeAll { $0.id.lowercased() == id }
      if change.action == "saveBookmark" { rows.insert(change.bookmark, at: 0) }
    }
    return rows
  }

  private func acknowledge(_ request: WatchRequest, address: String) {
    let mark = request.bookmark
    var pages = storage.dictionary(forKey: cacheKey(address)) as? [String: [Data]] ?? [:]
    var saved = mark
    saved.revision += 1
    saved.id = saved.id.lowercased()
    // A partial item page would hide other marks inherited from the global page.
    // Only update item pages previously populated by a server response.
    for key in Set(pages.keys).union([""]) {
      var rows = pages[key] ?? []
      let index = rows.firstIndex {
        (try? VideoMark(serializedBytes: $0))?.id.lowercased() == saved.id
      }
      guard index != nil || key.isEmpty || key == mark.itemID else { continue }
      if let index { rows.remove(at: index) }
      if request.action == "saveBookmark", let bytes = try? saved.serializedData() {
        rows.insert(bytes, at: index ?? 0)
      }
      pages[key] = rows
    }
    storage.set(pages, forKey: cacheKey(address))
  }

  func discard(_ id: String, address: String) {
    guard inFlight[address] != id else { return }
    var items = pending(address)
    items[id] = nil
    storage.set(items, forKey: key(address))
  }

  func changes(_ address: String, item: String = "") -> [WatchRequest] {
    pending(address).values.compactMap { try? WatchRequest(serializedBytes: $0) }
      .filter { item.isEmpty || $0.bookmark.itemID == item }
      .sorted { $0.bookmark.id < $1.bookmark.id }
  }

  func flush(_ client: PlaybackClient) async {
    await replay(client.address) { request in _ = try await client.watch(request) }
  }

  func replay(_ address: String, send: (WatchRequest) async throws -> Void) async {
    guard sending.insert(address).inserted else { return }
    defer { sending.remove(address) }
    for (id, bytes) in pending(address) {
      guard !Task.isCancelled else { return }
      guard pending(address)[id] == bytes, let request = try? WatchRequest(serializedBytes: bytes)
      else { continue }
      inFlight[address] = id
      defer { inFlight[address] = nil }
      do {
        try await send(request)
        inFlight[address] = nil
        if pending(address)[id] == bytes {
          acknowledge(request, address: address)
          discard(id, address: address)
        }
      } catch {
        // Keep conflicting changes for explicit review. A disconnected server
        // needs only one attempt per retry interval.
        guard let code = (error as? ConnectError)?.code,
          code == .failedPrecondition || code == .invalidArgument
        else { return }
      }
    }
  }
}
