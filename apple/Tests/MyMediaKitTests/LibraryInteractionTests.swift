#if os(macOS)
  import Connect
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  private func fixtureClip() -> Clip {
    var clip = Clip()
    clip.id = UUID().uuidString.lowercased()
    clip.libraryID = UUID().uuidString.lowercased()
    clip.libraryName = "动作片"
    clip.title = "星河"
    clip.playable = true
    clip.technical = "4K HDR HEVC"
    clip.fields = [
      .with {
        $0.key = "actors"
        $0.value = "小明"
      },
      .with {
        $0.key = "country"
        $0.value = "中国"
      },
      .with {
        $0.key = "summary"
        $0.value = "科幻冒险"
      },
    ]
    return clip
  }

  @Test @MainActor func homeRestoresPinnedAndFavoriteSectionsDuringConflict() async throws {
    let name = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: name))
    defer { storage.removePersistentDomain(forName: name) }
    let client = PlaybackClient(address: "file:///offline-" + name)
    let store = ShelfStore(client: client, storage: storage) { _ in
      throw ConnectError(code: .aborted, message: nil)
    }
    let clip = fixtureClip()
    var playlist = Playlist.new([clip.id])
    playlist.title = "追剧"
    playlist.pinned = true
    await store.change("save", list: playlist)
    await store.change("favorite", favorite: .work(clip))
    await store.change("favorite", favorite: Favorite.people(clip).first)
    #expect(store.conflict && store.data.favorites.count == 2)
    let theme = ThemeStore(client.address, storage: storage)
    theme.save(AppearanceSettings(), enabled: true)
    var remote = AppearanceSettings()
    remote.radius = 25
    await theme.sync { _ in ThemeRevision(revision: 2, settings: remote) }
    let home = ShelfHome(
      store: store, rows: [HomeRow(.favorites), HomeRow(.pinned)], local: [clip])
    try await render(home.environment(\.themeStore, theme).environment(\.scenePhase, .inactive))
    try await render(FavoriteLibrary(store: store))
    try await render(PlaylistLibrary(store: store))
    await store.resolve(duplicate: false)
    #expect(store.data.playlists.isEmpty && store.pending.count == 2)
  }

  @Test @MainActor func homeRestoresSmartListsAndConnectionFailure() async throws {
    let address = "file:///offline-" + UUID().uuidString
    let clip = fixtureClip()
    let library = Mymedia_V1_Library.with {
      $0.id = clip.libraryID
      $0.name = clip.libraryName
      $0.kind = "movie"
    }
    let key = LibraryLists.key(address, library.id)
    defer { UserDefaults.standard.removeObject(forKey: key) }
    LibraryLists(saved: ["未看": CatalogRules(values: ["watch": "new"])]).write(key)
    let store = ShelfStore.shared(PlaybackClient(address: address))
    let home = ShelfHome(
      store: store, rows: [HomeRow(.smart), HomeRow(.libraries)], libraries: [library])
    try await render(home.environment(\.scenePhase, .active))
    #expect(!store.message.isEmpty)
  }

  @Test @MainActor func homeAndFavoritesRestorePlayableCards() async throws {
    let name = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: name))
    defer { storage.removePersistentDomain(forName: name) }
    let client = PlaybackClient(address: "file:///offline-" + name)
    let clip = fixtureClip()
    var unavailable = clip
    unavailable.id = UUID().uuidString
    unavailable.playable = false
    let response = ShelfData.with {
      $0.following = [clip.id, unavailable.id]
      $0.continuing = [clip.id]
      $0.today = [clip.id]
      $0.favorites = [.work(clip)]
    }
    let store = ShelfStore(client: client, storage: storage) { _ in response }
    await store.sync(home: true)
    let restored = ShelfStore(client: client, storage: storage)
    #expect(restored.data.following == response.following)
    let home = ShelfHome(
      store: restored,
      rows: [HomeRow(.following), HomeRow(.today), HomeRow(.continuing)],
      clips: [clip.id: clip, unavailable.id: unavailable])
    try await render(home.environment(\.scenePhase, .inactive))
    try await render(FavoriteLibrary(store: restored, cards: [clip.id: clip]))
  }

  @Test @MainActor func catalogRendersPagedProfilesAndLocalContent() async throws {
    let clip = fixtureClip()
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    var pages = CatalogPages()
    pages.receive(
      .with {
        $0.items = [clip]
        $0.next = "page-2"
        $0.literalSearch = true
      })
    let query = CatalogQuery(
      library: "", search: "小明", filter: "", allLibraries: true, group: "person")
    let layout = PosterLayout(fields: [.title, .country, .technical])
    try await render(
      NavigationStack {
        CatalogBrowser(
          client: client, kind: "movie", query: query, pages: pages, layout: layout, loading: false)
      })
    let unit = Mymedia_V1_ContentUnit.with {
      $0.title = "开场"
      $0.group = "第一卷"
      $0.line = 15
    }
    for kind in ["music", "novel"] {
      try await render(
        LocalIndex(
          client: client, library: clip.libraryID, item: clip,
          kind: kind, units: [unit], total: 2))
    }
  }

  @Test @MainActor func offlineCacheControlsAndDetails() async throws {
    let name = UUID().uuidString
    let client = PlaybackClient(address: "file:///offline-" + name)
    let key = "MyMedia.pauseMirror." + client.address
    let root = FileManager.default.temporaryDirectory.appending(path: name)
    defer {
      try? FileManager.default.removeItem(at: root)
      UserDefaults.standard.removeObject(forKey: key)
    }
    let mirror = try LibraryMirror(directory: root)
    let clip = fixtureClip()
    let batch = LibraryDelta.with {
      $0.items = [clip]
      $0.cursor = "initial"
    }
    try await mirror.apply(batch, server: client.address, limit: 1 << 20)
    try await render(CachedLibrary(client: client, mirror: mirror, offset: 50, action: "同步"))
    #expect(try await mirror.status(client.address).count == 1)
    try await render(
      NavigationStack { CachedEntry(client: client, clip: clip, mirror: mirror).detail })
    try await render(CachedLibrary(client: client, mirror: mirror, action: "重建索引"))
    #expect(try await mirror.status(client.address).cursor == "initial")
    try await render(CachedLibrary(client: client, mirror: mirror, action: "清理缓存"))
    #expect(try await mirror.status(client.address).count == 0)
    #expect(UserDefaults.standard.bool(forKey: key))
    try await render(CachedLibrary(client: client, mirror: mirror, action: "重建索引"))
    #expect(!UserDefaults.standard.bool(forKey: key))
  }

  @Test @MainActor func playlistImportHonorsFileLimitAndRegeneratesIdentity() throws {
    let path = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: path) }
    var list = Playlist.new([fixtureClip().id])
    list.title = "离线片单"
    try list.jsonUTF8Data().write(to: path)
    let result = try PlaylistLibrary.read(path)
    #expect(result.id != list.id && result.items == list.items)
    try Data(count: 1_000_001).write(to: path)
    #expect(throws: URLError.self) { try PlaylistLibrary.read(path) }
  }
#endif
