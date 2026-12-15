import Foundation
import Observation
import SwiftUI

struct PendingMark: Codable, Equatable {
  let watched: Bool
  let timestamp: Double
}

@MainActor @Observable
final class OfflineMarks {
  static let shared = OfflineMarks()
  private let storage: UserDefaults
  private let key = "MyMedia.offlineMarks"
  private var pending: [String: [String: PendingMark]]
  private var sending = Set<String>()
  private(set) var warnings = [String: String]()
  private(set) var resolved = [String: Bool]()

  init(storage: UserDefaults = .standard) {
    self.storage = storage
    let bytes = storage.data(forKey: key) ?? Data()
    pending = (try? JSONDecoder().decode([String: [String: PendingMark]].self, from: bytes)) ?? [:]
  }

  func value(_ address: String, item: String) -> PendingMark? { pending[address]?[item] }

  func record(_ address: String, item: String, watched: Bool) {
    warnings[address + item] = nil
    resolved[address + item] = nil
    let change = PendingMark(watched: watched, timestamp: ViewingClock.shared.now(address))
    pending[address, default: [:]][item] = change
    storage.set(try? JSONEncoder().encode(pending), forKey: key)
  }

  func flush(_ client: PlaybackClient) async {
    let address = client.address
    await replay(address) { request in
      let result = try await client.watch(request)
      guard self.value(address, item: request.itemID)?.timestamp == request.offlineStarted else {
        return
      }
      if result.affected == 0 {
        guard let item = try await client.clips([request.itemID]).first else {
          self.warnings[address + request.itemID] = "原条目已移除，无法更新观看状态。"
          return
        }
        guard self.value(address, item: request.itemID)?.timestamp == request.offlineStarted else {
          return
        }
        self.resolved[address + request.itemID] = item.progress.watched
        self.apply(
          address, item: item.id, watched: item.progress.watched, position: item.progress.position)
        try await LibraryMirror.shared?.progress(
          address, item: item.id, watched: item.progress.watched,
          position: item.progress.position)
      } else {
        try await LibraryMirror.shared?.progress(
          address, item: request.itemID, watched: request.watched, position: 0)
      }
    }
  }

  func replay(_ address: String, send: @MainActor (WatchRequest) async throws -> Void) async {
    guard pending[address]?.isEmpty == false, sending.insert(address).inserted else { return }
    defer { sending.remove(address) }
    while let (item, change) = pending[address]?.first {
      var request = WatchRequest()
      request.action = "mark"
      request.scope = "item"
      request.itemID = item
      request.watched = change.watched
      request.offlineStarted = change.timestamp
      do {
        try Task.checkCancellation()
        try await send(request)
      } catch { return }
      if pending[address]?[item] == change {
        pending[address]?[item] = nil
        storage.set(try? JSONEncoder().encode(pending), forKey: key)
      }
    }
  }

  func apply(_ address: String, item: String, watched: Bool, position: Double) {
    if let store = DownloadStore.shared, let copy = try? store.lookup(address, item: item) {
      copy.watched = watched
      copy.position = position
      store.persist()
    }
  }
}

struct OfflineMarkButton: View {
  let client: PlaybackClient
  let clip: Clip
  var copy: OfflineCopy?
  @State private var latest: Bool?
  private let marks = OfflineMarks.shared

  var body: some View {
    let pending = marks.value(client.address, item: clip.id)
    let watched =
      pending?.watched ?? copy?.watched ?? marks.resolved[client.address + clip.id] ?? latest
      ?? clip.progress.watched
    Button(watched ? "标为未看" : "标为已看", systemImage: watched ? "eye.slash" : "eye") {
      latest = !watched
      marks.record(client.address, item: clip.id, watched: !watched)
      marks.apply(client.address, item: clip.id, watched: !watched, position: 0)
      Task { await marks.flush(client) }
    }.buttonStyle(.borderless)
    if pending != nil { Text("观看状态已存本机，等待同步").font(.caption) }
    if let warning = marks.warnings[client.address + clip.id] { Text(warning).font(.caption) }
  }
}
