import Foundation
import MyMediaTransport
import SwiftUI
import Testing

@testable import MyMediaKit

@Test @MainActor func playlistIdentityAndPlaybackOrder() throws {
  let (first, next) = (UUID().uuidString.lowercased(), UUID().uuidString.lowercased())
  var list = Playlist.new([first]).appending([first, next, next])
  #expect(list.items == [first, next])
  #expect(!list.valid)
  list.title = "待看"
  list.summary = "跨库"
  list.coverID = first
  list.revision = 42
  list.pinned = true
  list.currentID = next
  #expect(list.valid)
  var firstClip = Clip()
  firstClip.id = first
  firstClip.playable = true
  var secondClip = firstClip
  secondClip.id = next
  let player = PlayerScreen(
    client: PlaybackClient(address: ""), clip: firstClip, episodes: [firstClip, secondClip],
    mode: "auto", playlistID: list.id)
  #expect(player.queue.map(\.id) == [first, next])
}

@Test @MainActor func shelfQueueSurvivesRestartAndIsolatesServers() async throws {
  let key = UUID().uuidString.lowercased()
  let defaults = try #require(UserDefaults(suiteName: key))
  defer { defaults.removePersistentDomain(forName: key) }
  let client = PlaybackClient(address: "file:///offline")
  let store = ShelfStore(client: client, storage: defaults)
  var clip = Clip()
  clip.title = "电影"
  clip.id = UUID().uuidString.lowercased()
  clip.fields = [
    .with {
      $0.key = "actors"
      $0.value = "张三、李四"
    },
    .with {
      $0.key = "directors"
      $0.value = "张三"
    },
    .with {
      $0.key = "characters"
      $0.value = "小明"
    },
  ]
  let people = Favorite.people(clip)
  #expect(people.map(\.name) == ["张三", "李四", "小明"])
  var playlist = Playlist.new([clip.id])
  playlist.title = "离线片单"
  await store.change("save", list: playlist)
  await store.change("play", list: playlist, item: clip.id)
  await store.change("favorite", favorite: .work(clip))
  await store.change("favorite", favorite: people[0])
  await store.change("unfavorite", favorite: people[0])
  await store.change("dismiss", item: clip.id)
  #expect(!store.message.isEmpty)
  let restored = ShelfStore(client: client, storage: defaults)
  #expect(restored.pending.count == 6)
  let times = restored.pending.filter(\.hasFavorite).map(\.operatedAt)
  #expect(times.count == 3 && times.allSatisfy { $0 > 0 })
  #expect(times == store.pending.filter(\.hasFavorite).map(\.operatedAt))
  #expect(restored.data.playlists.first?.currentID == clip.id)
  #expect(restored.data.favorites == [.work(clip)])
  #expect(ShelfStore(client: PlaybackClient(address: "another"), storage: defaults).pending.isEmpty)
  await restored.change("delete", list: playlist)
  #expect(restored.data.playlists.isEmpty)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func shelfSynchronizesConflictsAndCards() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let ids = [try #require(env["MYMEDIA_ITEM"]), try #require(env["MYMEDIA_ALT"])]
    let clips = try await client.clips(ids)
    #expect(clips.map(\.id) == ids)
    let key = UUID().uuidString.lowercased()
    let defaults = try #require(UserDefaults(suiteName: key))
    defer { defaults.removePersistentDomain(forName: key) }
    let store = ShelfStore(client: client, storage: defaults)
    var list = Playlist.new(ids)
    list.title = "跨库测试"
    list.pinned = true
    await store.change("save", list: list)
    let original = try #require(store.data.playlists.first)
    #expect(original.revision == 1 && store.pending.isEmpty)
    var edited = original
    edited.title = "远端"
    await store.change("save", list: edited)
    await store.change("save", list: original)
    #expect(store.conflict)
    await store.resolve(duplicate: true)
    #expect(!store.conflict && store.data.playlists.count == 2)
    await store.change("delete", list: original)
    #expect(store.conflict)
    await store.resolve(duplicate: false)
    #expect(!store.conflict && store.pending.isEmpty)
    await store.change("favorite", favorite: .work(clips[0]))
    await store.sync(home: true)
    // Recent additions show one representative per series across all versions.
    let series = Set(try #require(env["MYMEDIA_SERIES_IDS"]).components(separatedBy: ","))
    #expect(store.data.recent.filter(series.contains).count == 1)
    try await renderShelf(store, clips)
    await store.change("unfavorite", favorite: .work(clips[0]))
    for row in store.data.playlists { await store.change("delete", list: row) }
    #expect(store.data.playlists.isEmpty)
  }

  @MainActor private func renderShelf(_ store: ShelfStore, _ clips: [Clip]) async throws {
    let list = try #require(store.data.playlists.first)
    try await render(ShelfHome(address: store.client.address))
    try await render(HomeLayout(rows: .constant(HomeRow.standard)))
    try await render(PlaylistLibrary(store: store))
    try await render(PlaylistDestination(store: store, items: list.items))
    try await render(PlaylistEditor(store: store, list: list))
    try await render(PlaylistView(store: store, id: list.id))
    var row = HomeRow(.recent)
    row.grid = true
    try await render(HomeCards(row: row, store: store, items: clips))
    try await render(HomeCards(row: HomeRow(.featured), store: store, items: clips))
  }
#endif
