import Foundation
import MyMediaAPI
import MyMediaTransport
import Observation
import SwiftProtobuf

typealias ShelfCall = Mymedia_V1_ShelfRequest
typealias RecentSeason = Mymedia_V1_RecentSeason
typealias ShelfData = Mymedia_V1_ShelfResponse
typealias Playlist = Mymedia_V1_Playlist
typealias Favorite = Mymedia_V1_Favorite

extension PlaybackClient {
  func shelf(_ request: ShelfCall) async throws -> ShelfData {
    try await SystemRPC(address).shelf(request: request)
  }

}

// Refreshing an existing page must not change its layout or expose the offline list.
enum HomeSource {
  case initial, online, offline

  func showsCache(hasLocal: Bool) -> Bool {
    self == .offline && hasLocal
  }
}

struct HomePreview {
  let libraries: [Mymedia_V1_Library]
  let counts: LibraryCounts?
  let clips: [String: Clip]
  let created = ContinuousClock.now

  func valid(at now: ContinuousClock.Instant = .now) -> Bool {
    created.duration(to: now) < .seconds(120)
  }
}

@MainActor @Observable
final class ShelfStore {
  @ObservationIgnored var preview: HomePreview?
  // Keep presentation separate from freshness. Saving playback invalidates the
  // read, but existing cards can still open while that read is in flight.
  @ObservationIgnored private(set) var homeCards: [String: Clip] = [:]
  @ObservationIgnored private var homeRead: Task<Void, Never>?
  @ObservationIgnored private var lastHome: (revision: Int, time: ContinuousClock.Instant)?
  private static var endpoints: [String: ShelfStore] = [:]
  static func shared(_ client: PlaybackClient) -> ShelfStore {
    if let value = endpoints[client.address] { return value }
    let value = ShelfStore(client: client)
    endpoints[client.address] = value
    return value
  }

  @ObservationIgnored private var snapshot = ViewingSnapshot()
  @ObservationIgnored private var checking = false

  func checkViewingChanges(fetch: (String) async throws -> WatchReply) async throws -> Bool {
    guard !checking else { return false }
    checking = true
    defer { checking = false }
    let reply = try await fetch(snapshot.cursor)
    try Task.checkCancellation()
    guard snapshot.receive(reply) else { return false }
    ViewingChanges.shared.playbackSaved(client.address)
    return true
  }

  struct ViewingTask<Value: Equatable>: Equatable {
    let value: Value
    let revision: Int
  }

  func viewingTask<Value: Equatable>(_ value: Value) -> ViewingTask<Value> {
    ViewingTask(value: value, revision: ViewingChanges.shared.revision(client.address))
  }

  let client: PlaybackClient
  let directory: LibraryDirectory
  @ObservationIgnored var now: () -> ContinuousClock.Instant = { .now }
  private let send: @MainActor (ShelfCall) async throws -> ShelfData
  private let storage: UserDefaults
  private let key: String
  private(set) var data = ShelfData()
  private(set) var favoriteChanged: ContinuousClock.Instant?
  private(set) var pending: [ShelfCall] = []
  private(set) var conflict = false
  private(set) var busy = false
  private(set) var syncFailed = false
  var message = ""

  init(
    client: PlaybackClient, storage: UserDefaults = .standard,
    send: (@MainActor (ShelfCall) async throws -> ShelfData)? = nil
  ) {
    self.send = send ?? client.shelf
    self.client = client
    directory = LibraryDirectory(address: client.address)
    self.storage = storage
    key = "MyMedia.shelf." + client.address
    pending = (storage.array(forKey: key + ".queue") as? [Data] ?? []).compactMap {
      try? ShelfCall(serializedBytes: $0)
    }
    restore()
    if !mirrorPaused, let bytes = storage.data(forKey: key + ".cards"),
      let page = try? CatalogClient.Page(serializedBytes: bytes)
    {
      homeCards = Dictionary(
        page.items.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    }
  }

  private var mirrorPaused: Bool {
    storage.bool(forKey: "MyMedia.pauseMirror." + client.address)
  }

  private(set) var clearedCards = 0

  func clearHomeCards() {
    clearedCards += 1
    discardCards()
  }

  private func discardCards() {
    preview = nil
    homeCards = [:]
    storage.removeObject(forKey: key + ".cards")
  }

  func rememberHome(_ page: [Clip], revision: Int) {
    guard revision == ViewingChanges.shared.revision(client.address) else { return }
    guard !page.isEmpty else {
      discardCards()
      return
    }
    homeCards = Dictionary(page.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    // Bound the launch cache independently of customized shelf sizes.
    guard !mirrorPaused else { return }
    var snapshot = CatalogClient.Page()
    snapshot.items = Array(page.prefix(24))
    guard let bytes = try? snapshot.serializedData(), bytes.count <= 256 * 1024 else {
      storage.removeObject(forKey: key + ".cards")
      return
    }
    if storage.data(forKey: key + ".cards") != bytes { storage.set(bytes, forKey: key + ".cards") }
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
      data.favorites.removeAll { $0.matchesIdentity(fav) }
      if change.action == "favorite" { data.favorites.insert(fav, at: 0) }
    case "dismiss": data.continuing.removeAll { $0 == change.itemID }
    default: break
    }
  }

  func enqueue(_ original: ShelfCall) {
    var change = original
    if change.hasFavorite && change.operatedAt == 0 {
      change.operatedAt = ViewingClock.shared.now(client.address)
    }
    if change.hasFavorite {
      favoriteChanged = .now
      CatalogPreviewStore.shared.invalidate(client.address)
    }
    lastHome = nil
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

  private func restore() {
    data = storage.data(forKey: key).flatMap { try? ShelfData(serializedBytes: $0) } ?? ShelfData()
    for call in pending { apply(call) }
  }

  private func acknowledge(_ first: ShelfCall, reply: ShelfData) throws {
    var committed =
      storage.data(forKey: key).flatMap { try? ShelfData(serializedBytes: $0) } ?? ShelfData()
    if first.action == "play" {
      if let index = committed.playlists.firstIndex(where: { $0.id == first.playlist.id }) {
        committed.playlists[index].currentID = first.itemID
      }
    } else {
      committed.playlists = reply.playlists
      committed.favorites = reply.favorites
      if first.action == "dismiss" { committed.continuing.removeAll { $0 == first.itemID } }
    }
    storage.set(try committed.serializedData(), forKey: key)
    if first.hasFavorite {
      favoriteChanged = .now
      CatalogPreviewStore.shared.invalidate(client.address)
    }
    pending.removeFirst()
    persist()
  }

  // Rehydrate the last shelf while the network refresh runs. Never resurrect a
  // preview invalidated by a playback change or a source deletion.
  func mirroredHome(rows: [HomeRow], mirror: LibraryMirror) async -> [String: Clip]? {
    let address = client.address
    guard ViewingChanges.shared.revision(address) == 0 else { return nil }
    let snapshot = data
    let ids = HomeRow.clipIDs(rows, data: snapshot)
    guard !ids.isEmpty, let cached = try? await mirror.cachedItems(address, ids: ids),
      !cached.isEmpty, data == snapshot, ViewingChanges.shared.revision(address) == 0
    else { return nil }
    return cached
  }

  // A split view can mount the same home twice while settling its navigation state.
  // Let a replacement view join the original read even when the first view disappears.
  func loadHome(force: Bool = false) async {
    if let homeRead { await homeRead.value }
    guard !Task.isCancelled else { return }
    let revision = ViewingChanges.shared.revision(client.address)
    if !force, pending.isEmpty, !syncFailed, let lastHome, lastHome.revision == revision,
      lastHome.time.duration(to: now()) < .seconds(1)
    {
      return
    }
    let task = Task.immediate { await sync(home: true) }
    homeRead = task
    await task.value
    if homeRead == task { homeRead = nil }
  }

  private func flushPending() async throws {
    while let first = pending.first {
      do {
        let reply = try await send(first)
        try acknowledge(first, reply: reply)
      } catch let error as ConnectError where error.code == .aborted {
        guard await mergeIfIndependent(first) else { throw error }
        let merged = pending[0]
        let reply = try await send(merged)
        try acknowledge(merged, reply: reply)
      }
    }
  }

  func sync(home: Bool = false) async {
    guard !busy, !conflict else { return }
    busy = true
    let revision = ViewingChanges.shared.revision(client.address)
    lastHome = nil
    defer { busy = false }
    do {
      while true {
        try await flushPending()
        var request = ShelfCall()
        request.action = home ? "home" : "list"
        var reply = try await send(request)
        if !pending.isEmpty { continue }
        if !home {
          reply.recent = data.recent
          reply.recentSeasons = data.recentSeasons
          reply.updated = data.updated
          reply.today = data.today
          reply.following = data.following
          reply.continuing = data.continuing
          reply.nextUp = data.nextUp
          reply.unwatched = data.unwatched
        }
        data = reply
        storage.set(try reply.serializedData(), forKey: key)
        if home { lastHome = (revision, now()) }
        syncFailed = false
        message = ""
        return
      }
    } catch {
      guard !Task.isCancelled else { return }
      restore()
      syncFailed = true
      if let code = (error as? ConnectError)?.code, [.aborted, .invalidArgument].contains(code),
        !pending.isEmpty
      {
        conflict = true
        message = "服务器内容已变化或条目无效。请处理待同步操作。"
      } else {
        message = pending.isEmpty ? "未能同步媒体库。" : "已保存在本机，重连后同步。"
      }
    }
  }

  func resolve(duplicate: Bool) async {
    guard conflict, let first = pending.first else { return }
    if first.action == "save" {
      // Later edits were made on top of this local version. They must never land on
      // the original playlist simply because its revision happens to match.
      let original = first.playlist.id
      let copy = UUID().uuidString.lowercased()
      var revision: UInt32 = 0
      pending = pending.compactMap { request in
        guard request.hasPlaylist, request.playlist.id == original else { return request }
        guard duplicate else { return nil }
        var rewritten = request
        rewritten.playlist.id = copy
        rewritten.playlist.revision = revision
        if request.action == "save" {
          let suffix = "（本机）"
          if rewritten.playlist.title.utf8.count + suffix.utf8.count <= 300 {
            rewritten.playlist.title += suffix
          }
          revision += 1
        }
        return rewritten
      }
    } else {
      pending.removeFirst()
    }
    persist()
    restore()
    conflict = false
    await sync(home: true)
  }
}

extension ShelfStore {
  private func mergeIfIndependent(_ request: ShelfCall) async -> Bool {
    let local = request.playlist
    guard request.action == "save", local.revision > 0,
      let bytes = storage.data(forKey: key), let baseline = try? ShelfData(serializedBytes: bytes),
      let base = baseline.playlists.first(where: { $0.id == local.id }),
      base.revision == local.revision
    else { return false }
    var read = ShelfCall()
    read.action = "list"
    guard let latest = try? await send(read),
      let remote = latest.playlists.first(where: { $0.id == local.id }),
      remote.revision > base.revision, pending.first == request,
      !pending.dropFirst().contains(where: { $0.playlist.id == local.id }),
      let merged = local.merging(base: base, remote: remote)
    else { return false }
    pending[0].playlist = merged
    persist()
    restore()
    return true
  }
}

extension Playlist {
  func merging(base: Playlist, remote: Playlist) -> Playlist? {
    func combine<Value: Equatable>(_ path: KeyPath<Playlist, Value>) -> Value? {
      let before = base[keyPath: path]
      let ours = self[keyPath: path]
      let theirs = remote[keyPath: path]
      if ours == before { return theirs }
      return theirs == before || ours == theirs ? ours : nil
    }
    guard let title = combine(\.title), let summary = combine(\.summary),
      let cover = combine(\.coverID), let pinned = combine(\.pinned)
    else { return nil }
    var merged = remote
    merged.title = title
    merged.summary = summary
    merged.coverID = cover
    merged.pinned = pinned
    if let combined = combine(\.items) {
      merged.items = combined
    } else if items.starts(with: base.items), remote.items.starts(with: base.items) {
      merged = merged.appending(Array(items.dropFirst(base.items.count)))
    } else {
      return nil
    }
    guard merged.valid, cover.isEmpty || merged.items.contains(cover) else { return nil }
    if !merged.items.contains(merged.currentID) { merged.currentID = "" }
    return merged
  }
}
