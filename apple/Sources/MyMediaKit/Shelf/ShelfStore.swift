import Connect
import Foundation
import Observation
import SwiftProtobuf

typealias ShelfCall = Mymedia_V1_ShelfRequest
typealias ShelfData = Mymedia_V1_ShelfResponse
typealias Playlist = Mymedia_V1_Playlist
typealias Favorite = Mymedia_V1_Favorite

extension PlaybackClient {
  func shelf(_ request: ShelfCall) async throws -> ShelfData {
    try await StatusClient.client(address).shelf(request: request).result.get()
  }

  func clips(_ ids: [String]) async throws -> [Clip] {
    var result: [Clip] = []
    for offset in stride(from: 0, to: ids.count, by: 50) {
      try Task.checkCancellation()
      var request = Mymedia_V1_CatalogRequest()
      request.includeProgress = true
      request.skipStats = true
      request.itemIds = Array(ids[offset..<min(ids.count, offset + 50)])
      let page = try await StatusClient.client(address).catalog(request: request).result.get()
      result += page.items
    }
    return result
  }
}

@MainActor @Observable
final class ShelfStore {
  private static var endpoints: [String: ShelfStore] = [:]
  static func shared(_ client: PlaybackClient) -> ShelfStore {
    if let value = endpoints[client.address] { return value }
    let value = ShelfStore(client: client)
    endpoints[client.address] = value
    return value
  }

  let client: PlaybackClient
  private let storage: UserDefaults
  private let key: String
  private(set) var data = ShelfData()
  private(set) var pending: [ShelfCall] = []
  private(set) var conflict = false
  private var busy = false
  var message = ""

  init(client: PlaybackClient, storage: UserDefaults = .standard) {
    self.client = client
    self.storage = storage
    key = "MyMedia.shelf." + client.address
    if let bytes = storage.data(forKey: key), let value = try? ShelfData(serializedBytes: bytes) {
      data = value
    }
    pending = (storage.array(forKey: key + ".queue") as? [Data] ?? []).compactMap {
      try? ShelfCall(serializedBytes: $0)
    }
    for call in pending { apply(call) }
  }

  private func persist() {
    storage.set(pending.compactMap { try? $0.serializedData() }, forKey: key + ".queue")
  }

  private func apply(_ change: ShelfCall) {
    switch change.action {
    case "play":
      if let idx = data.playlists.firstIndex(where: { $0.id == change.playlist.id }) {
        data.playlists[idx].currentID = change.itemID
      }
    case "save", "delete":
      var list = change.playlist
      data.playlists.removeAll { $0.id == list.id }
      if change.action == "save" {
        list.revision += 1
        data.playlists.insert(list, at: 0)
      }
    case "favorite", "unfavorite":
      let fav = change.favorite
      data.favorites.removeAll {
        $0.kind == fav.kind
          && (fav.kind == "work"
            ? $0.itemID == fav.itemID : $0.name.lowercased() == fav.name.lowercased())
      }
      if change.action == "favorite" { data.favorites.insert(fav, at: 0) }
    case "dismiss": data.continuing.removeAll { $0 == change.itemID }
    default: break
    }
  }

  func enqueue(_ change: ShelfCall) {
    pending.append(change)
    apply(change)
    persist()
  }

  func change(_ action: String, list: Playlist? = nil, favorite: Favorite? = nil, item: String = "")
    async
  {
    var request = ShelfCall()
    request.action = action
    if let list { request.playlist = list }
    if let favorite { request.favorite = favorite }
    request.itemID = item
    enqueue(request)
    await sync()
  }

  func sync(home: Bool = false) async {
    guard !busy, !conflict else { return }
    busy = true
    defer { busy = false }
    do {
      while true {
        while let first = pending.first {
          _ = try await client.shelf(first)
          pending.removeFirst()
          persist()
        }
        var request = ShelfCall()
        request.action = home ? "home" : "list"
        var reply = try await client.shelf(request)
        if !pending.isEmpty { continue }
        if !home {
          reply.recent = data.recent
          reply.updated = data.updated
          reply.today = data.today
          reply.following = data.following
          reply.continuing = data.continuing
          reply.nextUp = data.nextUp
        }
        data = reply
        storage.set(try reply.serializedData(), forKey: key)
        message = ""
        return
      }
    } catch {
      if let code = (error as? ConnectError)?.code, [.aborted, .invalidArgument].contains(code),
        !pending.isEmpty
      {
        conflict = true
        message = "服务器内容已变化或条目无效。请处理待同步操作。"
      } else if !Task.isCancelled {
        message = pending.isEmpty ? "离线，正在显示本机记录。" : "已保存在本机，重连后同步。"
      }
    }
  }

  func resolve(duplicate: Bool) async {
    guard conflict, let first = pending.first else { return }
    pending.removeFirst()
    if duplicate && first.action == "save" {
      var request = first
      request.playlist.id = UUID().uuidString.lowercased()
      request.playlist.revision = 0
      request.playlist.title += "（本机）"
      pending.insert(request, at: 0)
    }
    persist()
    conflict = false
    await sync(home: true)
  }
}
