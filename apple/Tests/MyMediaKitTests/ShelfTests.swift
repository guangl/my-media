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

#if os(macOS)
  @Test @MainActor func creditProfileSeparatesNamesRolesAndCharacters() async throws {
    var film = Clip()
    film.id = UUID().uuidString.lowercased()
    film.title = "星空"
    film.libraryName = "电影"
    film.fields = [
      .with {
        $0.key = "actors"
        $0.value = " 周明、周明远 / Ada "
      },
      .with {
        $0.key = "voices"
        $0.value = "周明；ada"
      },
      .with {
        $0.key = "characters"
        $0.value = "周明"
      },
    ]
    let entries = Favorite.people(film)
    let person = try #require(entries.first)
    let character = try #require(entries.last)
    #expect(person.credits(film) == ["actors", "voices"])
    #expect(person.availableRoles(in: [film]) == ["actors", "voices"])
    #expect(character.credits(film) == ["characters"])
    #expect(entries[2].credits(film) == ["actors", "voices"])
    var other = film
    other.fields = [
      .with {
        $0.key = "actors"
        $0.value = "周明远"
      }
    ]
    #expect(person.credits(other).isEmpty)
    let client = PlaybackClient(address: "file:///offline")
    let store = ShelfStore(client: client)
    try await render(CreditProfile(store: store, person: person))
    try await render(CreditProfile(store: store, person: character))
    try await render(
      CreditRows(client: client, person: person, role: "voices", items: [film, other]))
    try await render(CreditRows(client: client, person: person, role: "directors", items: [film]))
    try await render(ShelfActions(client: client, item: film, episodes: [film, other]))
  }
#endif

@Test func homeLayoutUpgradePreservesChoiceAndOrder() throws {
  var featured = HomeRow(.featured)
  featured.enabled = false
  featured.limit = 1
  var recent = HomeRow(.recent)
  recent.enabled = false
  let saved = try JSONEncoder().encode([recent, featured])
  let rows = HomeRow.restore(saved)
  #expect(rows.first == recent)
  #expect(!rows.contains { $0.id == .featured })
  #expect(rows.count == HomeRow.standard.count)
  #expect(HomeRow.restore(Data()) == HomeRow.standard)
  #expect(HomeRow.restore(try JSONEncoder().encode([recent, recent])) == HomeRow.standard)
  var data = ShelfData()
  data.updated = ["other"]
  data.recent = ["new"]
  #expect(featured.items(data) == ["other"])
  #expect(HomeRow.displayed(rows).first == HomeRow(.featured))
  #expect(HomeRow(.recent).items(data) == ["new"])
}

#if os(macOS)
  @Test @MainActor func offlineShelfRecoveryAndMissingItems() async throws {
    let client = PlaybackClient(address: "file:///missing-" + UUID().uuidString)
    let key = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: key))
    defer { defaults.removePersistentDomain(forName: key) }
    let store = ShelfStore(client: client, storage: defaults)
    let list = Playlist.new([UUID().uuidString.lowercased()])
    #expect(await store.available(list.items).isEmpty)
    try await render(PlaylistView(store: store, id: list.id))
    try await render(ShelfHome(address: client.address))
  }
#endif

@Test @MainActor func shelfConflictKeepsDependentEditsOffOriginal() async throws {
  let key = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: key))
  defer { defaults.removePersistentDomain(forName: key) }
  let client = PlaybackClient(address: "file:///unreachable")
  var list = Playlist.new(["first"])
  list.title = "第一个修改"
  list.revision = 5
  let store = ShelfStore(client: client, storage: defaults) { call in
    if call.playlist.id == list.id { throw ConnectError(code: .aborted, message: nil) }
    throw URLError(.networkConnectionLost)
  }
  await store.change("save", list: list)
  var edit = try #require(store.data.playlists.first)
  edit.title = "第二个修改"
  await store.change("save", list: edit)
  await store.change("play", list: edit, item: "first")
  #expect(store.conflict)
  await store.resolve(duplicate: true)
  let restored = ShelfStore(client: client, storage: defaults)
  let local = try #require(restored.data.playlists.first)
  #expect(local.id != list.id && local.revision == 2)
  #expect(local.title == "第二个修改（本机）" && local.currentID == "first")
  #expect(restored.pending.map(\.playlist.revision) == [0, 1, 2])
  #expect(restored.pending.allSatisfy { $0.playlist.id == local.id })
}

@Test @MainActor func shelfPersistsAcknowledgementBeforeRefresh() async throws {
  let key = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: key))
  defer { defaults.removePersistentDomain(forName: key) }
  let client = PlaybackClient(address: "file:///unreachable")
  let store = ShelfStore(client: client, storage: defaults) { call in
    guard call.action == "favorite" else { throw URLError(.networkConnectionLost) }
    var result = ShelfData()
    result.favorites = [call.favorite]
    return result
  }
  var clip = Clip()
  clip.id = "film"
  await store.change("favorite", favorite: .work(clip))
  let restored = ShelfStore(client: client, storage: defaults)
  #expect(restored.pending.isEmpty)
  #expect(restored.data.favorites == [.work(clip)])
}

@Test func peopleSearchPrioritizesExactMatchesAndKeepsRolesSeparate() {
  var clip = Clip()
  clip.fields = [
    .with {
      $0.key = "voices"
      $0.value = "小明、明"
    },
    .with {
      $0.key = "actors"
      $0.value = "小明、明天"
    },
    .with {
      $0.key = "characters"
      $0.value = "阿明"
    },
  ]
  let people = Favorite.matches("明", group: "person", clips: [clip, clip])
  #expect(people.first?.name == "明" && people.count == 3)
  #expect(Favorite.matches("明", group: "character", clips: [clip]).map(\.name) == ["阿明"])
  #expect(Favorite.matches("明", group: "work", clips: [clip]).isEmpty)
}

@Test @MainActor func shelfMergesIndependentChangesAndConcurrentAppends() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  var base = Playlist.new(["one"])
  base.title = "原始"
  base.revision = 1
  var server = ShelfData()
  server.playlists = [base]
  let store = ShelfStore(client: PlaybackClient(address: "a"), storage: storage) { call in
    if call.action == "save" {
      guard call.playlist.revision == server.playlists[0].revision else {
        throw ConnectError(code: .aborted, message: nil)
      }
      server.playlists = [call.playlist]
      server.playlists[0].revision += 1
    }
    return server
  }
  await store.sync()
  var local = base.appending(["two", "three"])
  local.summary = "本机简介"
  var remote = base.appending(["three", "four"])
  remote.revision = 2
  remote.title = "远端标题"
  server.playlists = [remote]
  await store.change("save", list: local)
  let result = try #require(store.data.playlists.first)
  #expect(result.items == ["one", "three", "four", "two"])
  #expect(result.revision == 3 && result.title == remote.title && result.summary == local.summary)
  #expect(!store.conflict && store.pending.isEmpty)
  local.title = "本机标题"
  #expect(local.merging(base: base, remote: remote) == nil)
}

@Test @MainActor func homeRestoresOnlyVisibleCardsWhileRefreshingAfterRestart() async throws {
  let address = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: address))
  let root = FileManager.default.temporaryDirectory.appending(path: address)
  defer {
    defaults.removePersistentDomain(forName: address)
    try? FileManager.default.removeItem(at: root)
  }
  let mirror = try LibraryMirror(directory: root)
  let batch = mirrorBatch(0..<6, cursor: "first", reset: true)
  try await mirror.apply(batch, server: address, limit: 1 << 20)
  try await mirror.apply(mirrorBatch(6..<7, cursor: "other"), server: "other", limit: 1 << 20)
  let client = PlaybackClient(address: address)
  let first = ShelfStore(client: client, storage: defaults) { _ in
    .with {
      $0.updated = ["item-1", "item-0"]
      $0.continuing = ["item-1", "item-6"]
      $0.recent = ["item-2", "item-3"]
      $0.unwatched = ["item-4"]
      $0.favorites = [.work(batch.items[5])]
    }
  }
  await first.loadHome()
  let restored = ShelfStore(client: client, storage: defaults) { _ in
    Issue.record("Restoring the preview should not need a server request")
    return ShelfData()
  }
  var recent = HomeRow(.recent)
  recent.limit = 1
  var hidden = HomeRow(.unwatched)
  hidden.enabled = false
  let rows = [HomeRow(.continuing), recent, hidden, HomeRow(.favorites)]
  #expect(
    HomeRow.clipIDs(rows, data: restored.data) == [
      "item-1", "item-0", "item-6", "item-2", "item-5",
    ])
  let cached = await restored.mirroredHome(rows: rows, mirror: mirror)
  let cards = try #require(cached)
  #expect(Set(cards.keys) == ["item-0", "item-1", "item-2", "item-5"])
  #expect(
    HomeRow(.featured).visible(restored.data, clips: cards).map(\.id) == ["item-1", "item-0"])
  ViewingChanges.shared.sourcesDeleted(address)
  #expect(await restored.mirroredHome(rows: rows, mirror: mirror) == nil)
}

@Test @MainActor func homeRecoversAfterAnInitialConnectionFailure() async throws {
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  var calls = 0
  let client = PlaybackClient(address: "file:///offline")
  let store = ShelfStore(client: client, storage: defaults) { request in
    #expect(request.action == "home")
    calls += 1
    if calls == 1 { throw URLError(.notConnectedToInternet) }
    return ShelfData.with { $0.recent = ["new"] }
  }
  await store.sync(home: true)
  #expect(store.syncFailed)
  #expect(!store.message.contains("正在显示本机记录"))
  await store.sync(home: true)
  #expect(!store.syncFailed && store.message.isEmpty)
  #expect(store.data.recent == ["new"])
}

@Test @MainActor func remountedHomeReusesSuccessAndManualRefreshStillFetches() async throws {
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  var calls = 0
  let start = ContinuousClock.now
  let store = ShelfStore(
    client: PlaybackClient(address: "file:///home"), storage: defaults
  ) { _ in
    calls += 1
    return ShelfData()
  }
  store.now = { start }
  async let first: Void = store.loadHome()
  async let second: Void = store.loadHome()
  _ = await (first, second)
  await store.loadHome()
  #expect(calls == 1)
  await store.loadHome(force: true)
  #expect(calls == 2)
}

@Test @MainActor func bulkRemovalSurvivesConflictAndOfflineRestart() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let client = PlaybackClient(address: "file:///playlist-test")
  var base = Playlist.new(["a", "b", "c"])
  base.title = "本地"
  base.coverID = "a"
  base.currentID = "b"
  base.revision = 1
  var remote = base
  let store = ShelfStore(client: client, storage: storage) { call in
    if call.action == "save" {
      if call.playlist.revision == 1 { throw ConnectError(code: .aborted, message: nil) }
      throw URLError(.networkConnectionLost)
    }
    return ShelfData.with { $0.playlists = [remote] }
  }
  await store.sync()
  remote.title = "远端修改"
  remote.revision = 2
  var edited = base
  var marked: Set<String> = ["a", "b"]
  var clips = base.items.map { id in Clip.with { $0.id = id } }
  edited.removeSelection(&marked, clips: &clips)
  #expect(clips.map(\.id) == ["c"] && marked.isEmpty)
  await store.change("save", list: edited)
  #expect(store.syncFailed && !store.conflict && store.pending.count == 1)
  let restarted = ShelfStore(client: client, storage: storage) { call in
    if call.action == "save" {
      #expect(call.playlist.revision == 2)
      remote = call.playlist
      remote.revision += 1
    }
    return ShelfData.with { $0.playlists = [remote] }
  }
  let restored = try #require(restarted.data.playlists.first)
  #expect(restored.title == "远端修改" && restored.items == ["c"])
  #expect(restored.currentID.isEmpty && restored.coverID.isEmpty)
  await restarted.sync()
  #expect(restarted.pending.isEmpty && remote.revision == 3)
  #expect(remote.currentID.isEmpty && remote.coverID.isEmpty)
}

@Test @MainActor func launchCardsAreBoundedAndIsolatedFromFreshPlaybackAndOtherServers() throws {
  let address = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: address))
  defer { defaults.removePersistentDomain(forName: address) }
  let client = PlaybackClient(address: address)
  let first = ShelfStore(client: client, storage: defaults)
  let page = mirrorBatch(0..<30, cursor: "page").items
  let revision = ViewingChanges.shared.revision(address)
  first.rememberHome(page, revision: revision)
  #expect(first.homeCards.count == 30)
  let restored = ShelfStore(client: client, storage: defaults)
  #expect(restored.preview == nil)
  #expect(restored.homeCards.count == 24)
  #expect(restored.homeCards[page[0].id] == page[0])
  let other = ShelfStore(client: PlaybackClient(address: address + "-other"), storage: defaults)
  #expect(other.homeCards.isEmpty)
  restored.clearHomeCards()
  #expect(ShelfStore(client: client, storage: defaults).homeCards.isEmpty)
  defaults.set(true, forKey: "MyMedia.pauseMirror." + address)
  restored.rememberHome(page, revision: revision)
  #expect(ShelfStore(client: client, storage: defaults).homeCards.isEmpty)
}

@Test @MainActor func playbackRetainsHomeCardsButDeletionRejectsLateResults() {
  let address = UUID().uuidString
  let client = PlaybackClient(address: address)
  let store = ShelfStore.shared(client)
  defer { store.clearHomeCards() }
  let page = mirrorBatch(0..<3, cursor: "page").items
  let revision = ViewingChanges.shared.revision(address)
  store.rememberHome(page, revision: revision)
  store.preview = HomePreview(libraries: [], counts: nil, clips: store.homeCards)
  ViewingChanges.shared.playbackSaved(address)
  #expect(store.preview == nil)
  #expect(store.homeCards[page[0].id] == page[0])
  let beforeDeletion = ViewingChanges.shared.revision(address)
  ViewingChanges.shared.sourcesDeleted(address)
  store.rememberHome(page, revision: beforeDeletion)
  #expect(store.homeCards.isEmpty)
  #expect(ShelfStore(client: client).homeCards.isEmpty)
}

#if os(macOS)
  @Test @MainActor func sidebarReusesVisibleRootsAndClearsPushedDestinations() {
    let stack = MediaStack()
    let first = UUID()
    let second = UUID()
    #expect(!stack.requiresReset(from: .downloads, to: .home))
    #expect(!stack.requiresReset(from: .home, to: .home))
    stack.destinations.insert(first)
    stack.destinations.insert(second)
    stack.destinations.remove(first)
    #expect(stack.requiresReset(from: .home, to: .favorites))
    #expect(stack.requiresReset(from: .collection("a"), to: .home))
    stack.destinations.remove(second)
    #expect(!stack.requiresReset(from: .favorites, to: .home))
    #expect(stack.requiresReset(from: .downloads, to: .downloads))
  }
#endif
