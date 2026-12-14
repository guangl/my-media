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
    guard !id.isEmpty, items[id] == nil else { throw URLError(.resourceUnavailable) }
    items[id] = try request.serializedData()
    storage.set(items, forKey: key(address))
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
        if pending(address)[id] == bytes { discard(id, address: address) }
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
