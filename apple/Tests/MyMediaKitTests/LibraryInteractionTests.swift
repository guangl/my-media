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
      store: store, rows: [HomeRow(.smart)], libraries: [library])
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
      $0.recent = [clip.id, unavailable.id]
      $0.continuing = [clip.id]
      $0.today = [clip.id]
      $0.favorites = [.work(clip)]
    }
    let store = ShelfStore(client: client, storage: storage) { _ in response }
    await store.sync(home: true)
    let restored = ShelfStore(client: client, storage: storage)
    #expect(restored.data.recent == response.recent)
    let home = ShelfHome(
      store: restored,
      rows: [HomeRow(.recent), HomeRow(.today), HomeRow(.continuing)],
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

  @Test @MainActor func expandedHomeShowsUnavailableEpisodesAndRetainsOrder() async throws {
    let name = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: name))
    defer { storage.removePersistentDomain(forName: name) }
    let client = PlaybackClient(address: "file:///offline-" + name)
    var first = fixtureClip()
    first.episode = "1"
    first.progress.position = 70
    first.progress.duration = 1300
    var second = fixtureClip()
    second.episode = "2"
    second.playable = false
    second.state = "offline"
    let response = ShelfData.with {
      $0.updated = [first.id, second.id]
      $0.recent = [second.id, first.id, "missing"]
      $0.continuing = [first.id]
      $0.favorites = [.work(first)]
    }
    let store = ShelfStore(client: client, storage: storage) { _ in response }
    await store.sync(home: true)
    let clips = [first.id: first, second.id: second]
    var row = HomeRow(.recent)
    row.title = ""
    row.limit = 1
    #expect(row.visible(response, clips: clips) == [second])
    #expect(row.visible(response, clips: clips, expanded: true) == [second, first])
    #expect(second.shelfUnavailable == "媒体离线")
    #expect(first.shelfPlayTitle == "继续播放 第 1 集 · 01:10")
    let home = ShelfHome(
      store: store, rows: [HomeRow(.featured), HomeRow(.continuing), row], clips: clips)
    try await render(home.environment(\.scenePhase, .inactive))
    try await render(NavigationStack { ExpandedShelf(row: row, store: store, clips: clips) })
    try await render(
      NavigationStack { ExpandedShelf(row: HomeRow(.next), store: store, clips: [:]) })
  }

  @Test @MainActor func libraryGridUsesAllWorksWithoutRecentShelfData() async throws {
    let store = ShelfStore(client: PlaybackClient(address: "file:///offline-" + UUID().uuidString))
    var row = HomeRow(.recent)
    row.title = "番剧"
    let items = (1...55).map { number in
      var clip = fixtureClip()
      clip.id = String(number)
      clip.title = number == 55 ? "Zebra" : "Anime \(number)"
      return clip
    }
    #expect(PosterIndex(items).first["Z"] == "55")
    try await render(
      NavigationStack {
        ShelfPosterGrid(row: row, store: store, items: items, loading: false, library: "anime")
      })
  }

  @Test @MainActor func carouselHandlesLargeAndEmptyPlaylists() async throws {
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    let store = ShelfStore(client: client)
    var entries = (1...9).map { index in
      var clip = fixtureClip()
      clip.episode = String(index)
      return clip
    }
    entries[0].thumbnail = "/images/posters/sample.webp"
    entries[0].technical = "1920 × 1080 · Dolby Vision"
    entries[0].playable = false
    #expect(entries[0].shelfQuality == "HD DV")
    #expect(entries[0].shelfPlayTitle == "暂不可播")
    try await render(
      NavigationStack {
        VStack {
          FeatureBanner(store: store, items: [])
          FeatureBanner(store: store, items: entries)
          HomeTile(item: entries[0], client: client, resume: false, saved: true)
            .frame(width: 160)
        }
      })
  }

  @Test @MainActor func directPlaybackRendersEvenWhenTheCatalogIsOffline() async throws {
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    var clip = fixtureClip()
    clip.series = "星河"
    clip.workKey = UUID().uuidString
    clip.season = "1"
    clip.episode = "2"
    let mark = PlaybackPoint(itemID: clip.id, start: 70)
    try await render(
      NavigationStack { DirectPlayback(client: client, clip: clip, initialMark: mark) })
    try await render(DirectPlayback(client: client, clip: fixtureClip()))
  }
#endif
