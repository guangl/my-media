import Connect
import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

@Test @MainActor func playlistIdentityAndPlaybackOrder() throws {
  let first = UUID().uuidString.lowercased()
  let next = UUID().uuidString.lowercased()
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

@Test func oldUpdateShelvesCollapseAtFirstPosition() throws {
  var added = HomeRow(.legacyAdded)
  added.enabled = false
  added.grid = true
  added.limit = 7
  var followed = HomeRow(.legacyFollowing)
  followed.enabled = false
  var updated = HomeRow(.legacyUpdated)
  func restore() throws -> [HomeRow] {
    HomeRow.restore(try JSONEncoder().encode([added, HomeRow(.next), followed, updated]))
  }
  let rows = try restore()
  #expect(rows.prefix(2).map(\.id) == [.recent, .next])
  #expect(rows.filter { $0.id == .recent }.count == 1)
  #expect(!rows.contains { $0.id.isLegacy })
  #expect(rows[0].enabled && rows[0].grid && rows[0].limit == 7)
  #expect(rows[0].title == "最近入库")
  updated.enabled = false
  #expect(try !restore()[0].enabled)
  #expect(HomeRow.restore(try JSONEncoder().encode(rows)) == rows)
}

@Test func posterIndexGroupsPinyinAndSkipsTitlePunctuation() {
  let clips = ["转生", "【我推的孩子】", "4 个人", "阿宅", "A10", "A2", "…"].map { title in
    Clip.with {
      $0.title = title
      $0.id = title
    }
  }
  let index = PosterIndex(clips)
  #expect(index.keys == ["#", "A", "W", "Z"])
  #expect(index.first["W"] == "【我推的孩子】")
  #expect(index.ids.filter { $0.hasPrefix("A") } == ["A2", "A10"])
  #expect(PosterIndex.offset(y: -4, height: 60, count: 4) == 0)
  #expect(PosterIndex.offset(y: 32, height: 60, count: 4) == 2)
  #expect(PosterIndex.offset(y: 61, height: 60, count: 4) == 3)
  #expect(PosterIndex.offset(y: 0, height: 0, count: 0) == nil)
}

@Test func indexPreviewFollowsTheSelectedLetterAndStaysOnScreen() {
  #expect(PosterIndex.previewOffset(index: 2, count: 5, height: 75, available: 600) == 0)
  #expect(PosterIndex.previewOffset(index: 3, count: 5, height: 75, available: 600) == 15)
  #expect(PosterIndex.previewOffset(index: 0, count: 20, height: 200, available: 200) == -38)
  #expect(PosterIndex.previewOffset(index: 19, count: 20, height: 200, available: 200) == 38)
}

@Test func libraryDirectoryHidesOnlyConfirmedEmptySources() throws {
  let data = Data(
    #"{"libraries":[{"id":"anime","works":192,"files":5166},{"id":"tv","files":0},{"id":"other","files":7}]}"#
      .utf8)
  let counts = try JSONDecoder().decode(LibraryCounts.self, from: data)
  let sources = ["anime", "tv", "other", "unknown"].map { id in
    Mymedia_V1_Library.with { $0.id = id }
  }
  #expect(counts.visible(sources).map(\.id) == ["anime", "other", "unknown"])
  #expect(counts.visible([sources[1]]).isEmpty)
  #expect(counts.libraries.first?.caption == "192 部")
  #expect(counts.libraries.last?.caption == "7 个文件")
}

@Test func restoredHomeDropsLibraryDirectoryWithoutChangingOtherRows() throws {
  var recent = HomeRow(.recent)
  recent.enabled = false
  let saved = try JSONEncoder().encode([HomeRow(.legacyLibraries), recent, HomeRow(.featured)])
  let rows = HomeRow.restore(saved)
  #expect(!rows.contains { $0.id == .legacyLibraries })
  #expect(rows.first == recent)
  #expect(!rows.contains { $0.id == .featured })
}

@Test func homeCacheRequiresConfirmedOfflineState() {
  #expect(!HomeSource.initial.showsCache(hasLocal: true))
  #expect(!HomeSource.online.showsCache(hasLocal: true))
  #expect(!HomeSource.offline.showsCache(hasLocal: false))
  #expect(HomeSource.offline.showsCache(hasLocal: true))
}

@Test func homeArtworkReservesOnlyTheGradientAboveTheNormalImage() {
  #expect(HomeArtwork.height(in: 912, expanded: false) == 456)
  let height = HomeArtwork.height(in: 800)
  let extra = HomeArtwork.extra(height: height)
  #expect(abs(height - extra - HomeArtwork.height(in: 800, expanded: false)) < 0.01)
  #expect(HomeArtwork.extra(height: HomeArtwork.height(in: 1200)) == 120)
  #expect(HomeArtwork.blend(extra: extra, top: 50, reduced: false) == 1)
  #expect(HomeArtwork.blend(extra: extra, top: -extra / 2, reduced: false) == 0.5)
  #expect(HomeArtwork.blend(extra: extra, top: -extra, reduced: false) == 0)
  #expect(HomeArtwork.blend(extra: extra, top: -extra, reduced: true) == 1)
  #expect(HomeArtwork.blend(extra: 0, top: 0, reduced: false) == 0)
}

@Test func homeCarouselWrapsInBothDirectionsAndHandlesShrinkingShelves() {
  #expect(HomeArtwork.index(-1, count: 5) == 4)
  #expect(HomeArtwork.index(5, count: 5) == 0)
  #expect(HomeArtwork.index(4, count: 3) == 1)
  #expect(HomeArtwork.index(-1, count: 1) == 0)
  #expect(HomeArtwork.index(0, count: 0) == 0)
}

@Test func homeVisibilityAndReorderingSurviveReload() throws {
  var rows = HomeRow.standard
  let index = try #require(rows.firstIndex { $0.id == .pinned })
  rows.move(fromOffsets: [index], toOffset: 0)
  rows[0].enabled = false
  let library = try #require(rows.firstIndex { $0.id == .libraryCards })
  #expect(rows[library].title == "媒体库")
  #expect(!rows[library].hasLimit)
  #expect(rows[0].title == "播放列表")
  rows[library].enabled = false
  let restored = HomeRow.restore(try JSONEncoder().encode(rows))
  #expect(restored == rows)
  #expect(restored.first?.id == .pinned)
  #expect(!restored.filter(\.enabled).contains { $0.id == .pinned })
}

@Test func visibleFavoritesExcludeCharactersWithoutDeletingThem() {
  var data = ShelfData()
  data.favorites = ["work", "character", "person"].map { kind in
    Favorite.with { $0.kind = kind }
  }
  #expect(data.visibleFavorites.map(\.kind) == ["work", "person"])
  #expect(data.favorites.count == 3)
}

@Test func carouselAlwaysPrecedesEditableShelves() throws {
  var banner = HomeRow(.featured)
  banner.enabled = false
  banner.limit = 1
  let library = HomeRow(.libraryCards)
  let recent = HomeRow(.recent)
  let saved = try JSONEncoder().encode([library, banner, recent])
  let editable = HomeRow.restore(saved)
  #expect(!HomeRow.standard.contains { $0.id == .featured })
  #expect(Array(HomeRow.displayed(editable).prefix(3)) == [HomeRow(.featured), library, recent])
  #expect(HomeRow.displayed([recent, banner, library]) == [HomeRow(.featured), recent, library])
  #expect(HomeRow.displayed([]) == [HomeRow(.featured)])
}

@Test func playlistOrderControlsRespectEdgesAndPreserveCover() {
  var list = Playlist.new(["a", "b", "c"])
  list.coverID = "a"
  list.shift("a", by: -1)
  list.shift("c", by: 1)
  list.shift("missing", by: 1)
  #expect(list.items == ["a", "b", "c"])
  list.shift("b", by: -1)
  list.shift("a", by: 1)
  #expect(list.items == ["b", "c", "a"])
  #expect(list.coverID == "a")
}
