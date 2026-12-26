#if os(macOS)
  import MyMediaAPI
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  private func shelfClip(_ episode: String) -> Clip {
    .with {
      $0.id = UUID().uuidString.lowercased()
      $0.title = "星河"
      $0.season = "1"
      $0.episode = episode
      $0.playable = true
      $0.provider = "bangumi"
      $0.externalID = "42"
      $0.fields = [
        .with { field in
          field.key = "voices"
          field.value = "杨青"
        },
        .with { field in
          field.key = "characters"
          field.value = "星辰"
        },
      ]
    }
  }

  private func shelfEndpoint() -> PlaybackClient {
    PlaybackClient(address: "file:///offline-" + UUID().uuidString)
  }

  @Test @MainActor func smartShelfHandlesDeletedAndExistingRules() async throws {
    let client = shelfEndpoint()
    let library = Mymedia_V1_Library.with {
      $0.id = UUID().uuidString
      $0.name = "科幻"
      $0.kind = "movie"
    }
    let key = LibraryLists.key(client.address, library.id)
    defer { UserDefaults.standard.removeObject(forKey: key) }
    LibraryLists(saved: ["未看": CatalogRules(values: ["watch": "new"])]).write(key)
    let route = MediaRoute.smart(library: library.id, name: "未看")
    let shell = MediaShell(address: client.address, libraries: [library], route: route)
    try await render(shell)
    #expect(LibraryLists.read(key).saved["未看"]?["watch"] == "new")
    LibraryLists().write(key)
    try await render(MediaShell(address: client.address, libraries: [library], route: route))
    try await render(shell.searchPanel)
    #expect(LibraryLists.read(key).saved.isEmpty)
  }

  private struct LeavingHome: View {
    let home: ShelfHome
    @State private var visible = true

    var body: some View {
      if visible {
        home.task {
          do { try await Task.sleep(for: .milliseconds(200)) } catch { return }
          visible = false
        }
      } else {
        Text("已离开首页")
      }
    }
  }

  @Test @MainActor func dismissingProgressPreservesTheSourceAndCommitsOnExit() async throws {
    let client = shelfEndpoint()
    let clip = shelfClip("3")
    let response = ShelfData.with { $0.continuing = [clip.id] }
    var dismissed: [String] = []
    let store = ShelfStore(client: client) { request in
      if request.action == "dismiss" { dismissed.append(request.itemID) }
      return response
    }
    await store.sync(home: true)
    let home = ShelfHome(
      store: store, rows: [HomeRow(.continuing)], clips: [clip.id: clip],
      dismissedID: clip.id)
    try await render(LeavingHome(home: home).environment(\.scenePhase, .inactive))
    let deadline = ContinuousClock.now.advanced(by: .seconds(3))
    while (dismissed.isEmpty || !store.data.continuing.isEmpty) && ContinuousClock.now < deadline {
      try await Task.sleep(for: .milliseconds(25))
    }
    #expect(dismissed == [clip.id])
    #expect(store.data.continuing.isEmpty)
  }

  @Test @MainActor func creditQueriesSendOnlyValidatedFilters() async throws {
    let store = ShelfStore(client: shelfEndpoint())
    let item = shelfClip("5")
    let person = try #require(Favorite.people(item).first)
    var calls = [Mymedia_V1_CatalogRequest]()
    func load(_ request: Mymedia_V1_CatalogRequest) async throws -> Mymedia_V1_CatalogResponse {
      calls.append(request)
      return .with {
        $0.next = "next"
        $0.items = [item]
      }
    }
    try await render(
      NavigationStack {
        CreditProfile(store: store, person: person, fetchPage: load, year: "2026", minRating: "7")
      })
    let request = try #require(calls.first)
    #expect(calls.map(\.after) == ["", "next"])
    #expect(request.allLibraries && request.searchGroup == "person")
    #expect(request.query == person.name)
    #expect(
      Dictionary(uniqueKeysWithValues: request.criteria.map { ($0.key, $0.value) }) == [
        "year": "2026", "minRating": "7",
      ])
    let sent = calls.count
    try await render(CreditProfile(store: store, person: person, fetchPage: load, year: "20xx"))
    #expect(calls.count == sent)
  }

  @Test @MainActor func bangumiCastShowsLinkedPerformersAndPendingFavorites() async throws {
    let store = ShelfStore.shared(shelfEndpoint())
    let item = shelfClip("1")
    let people = Favorite.people(item)
    #expect(people.map(\.name) == ["杨青", "星辰"])
    for favorite in people + [.work(item)] {
      store.enqueue(
        .with {
          $0.action = "favorite"
          $0.favorite = favorite
        })
    }
    try await render(
      NavigationStack {
        VStack {
          CastStrip(store: store, item: item)
          CreditLinks(store: store, item: item, expanded: true)
          ShelfActions(client: store.client, item: item, episodes: [item])
        }
      })
    try await render(
      NavigationStack {
        PerformerLinks(store: store, name: "杨青", id: "157")
      })
    #expect(store.data.favorites.count == 3)
  }

  @Test @MainActor func playlistSelectionKeepsCurrentVersionAndFiltersBySeason() {
    let first = shelfClip("1")
    let current = shelfClip("2")
    var other = shelfClip("1")
    other.season = "2"
    var unavailable = shelfClip("3")
    unavailable.playable = false
    let selection = PlaylistSelection(
      item: current, episodes: [first, shelfClip("2"), current, unavailable, other])
    #expect(selection.current == [current.id])
    #expect(selection.season == [first.id, current.id])
    #expect(selection.series == [first.id, current.id, other.id])
    #expect(PlaylistSelection(item: unavailable, episodes: []).current.isEmpty)
  }

  @Test @MainActor func playlistAddChecksSavedItemsAndSkipsDuplicates() async throws {
    var response = ShelfData()
    var saves = 0
    let store = ShelfStore(client: shelfEndpoint()) { request in
      if request.action == "save" {
        saves += 1
        response.playlists = [request.playlist]
      }
      return response
    }
    var list = Playlist.new()
    list.title = "追番"
    let first = shelfClip("1")
    let second = shelfClip("2")
    #expect(await store.addToPlaylist(list, items: []) == "没有可加入的播放条目")
    #expect(await store.addToPlaylist(list, items: [first.id]) == "已加入「追番」")
    list = try #require(store.data.playlists.first)
    #expect(await store.addToPlaylist(list, items: [first.id]) == "已在「追番」中")
    #expect(await store.addToPlaylist(list, items: [first.id, second.id]) == "已加入「追番」")
    #expect(store.data.playlists.first?.items == [first.id, second.id])
    #expect(saves == 2)
    let offline = ShelfStore(client: shelfEndpoint()) { _ in throw URLError(.notConnectedToInternet)
    }
    #expect(await offline.addToPlaylist(list, items: [second.id]) == "已保存在本机，等待同步")
    #expect(offline.pending.count == 1)
  }

  @Test @MainActor func playlistEditsKeepPreferredVersionsAndClearRemovedCover() async throws {
    let first = shelfClip("1")
    let alternate = shelfClip("1")
    let second = shelfClip("2")
    var missing = shelfClip("3")
    missing.playable = false
    let ids = ShelfActions.playlistItems([alternate, first, second, missing], preferred: first)
    #expect(ids == [first.id, second.id])
    var list = Playlist.new(ids)
    list.title = "片单"
    list.coverID = first.id
    list.currentID = first.id
    var clips = [first, second]
    let response = ShelfData.with { $0.playlists = [list] }
    let store = ShelfStore(client: shelfEndpoint()) { _ in response }
    await store.sync()
    try await render(NavigationStack { PlaylistView(store: store, id: list.id, clips: clips) })
    var selection: Set<String> = [first.id]
    try await render(PlaylistEditor(store: store, list: list, marked: selection))
    list.removeSelection(&selection, clips: &clips)
    #expect(list.items == [second.id] && clips == [second])
    #expect(selection.isEmpty && list.coverID.isEmpty && list.currentID.isEmpty)
    #expect(store.data.playlists == response.playlists)
  }

  @Test @MainActor func remoteSeekUpdatesVisibleShelfAndInvalidatesEpisodePreviews() async throws {
    let client = shelfEndpoint()
    let address = client.address
    let store = ShelfStore.shared(client)
    var clip = shelfClip("4")
    clip.workKey = "series"
    clip.progress.position = 841
    let cache = RecentEpisodes.shared
    cache.remember([clip], client: client, library: "anime", clip: clip)
    store.preview = HomePreview(libraries: [], counts: nil, clips: [clip.id: clip])
    let original = store.viewingTask([clip.id])
    let other = ShelfStore.shared(shelfEndpoint())
    let otherPage = other.viewingTask([clip.id])
    var reply = WatchReply()
    reply.count = 1
    reply.latestUnix = 10
    reply.records = [.with { $0.session = "oldest" }]
    let baseline = try await store.checkViewingChanges { cursor in
      #expect(cursor.isEmpty)
      return reply
    }
    #expect(!baseline)
    reply.records = []
    let unchanged = try await store.checkViewingChanges { cursor in
      #expect(cursor == "oldest")
      return reply
    }
    #expect(!unchanged && store.preview != nil)
    #expect(cache.read(client, library: "anime", clip: clip).first?.progress.position == 841)
    do {
      _ = try await store.checkViewingChanges { _ in throw URLError(.notConnectedToInternet) }
      Issue.record("Expected offline error")
    } catch is URLError {}
    #expect(store.viewingTask([clip.id]) == original)
    reply.latestUnix = 11
    let updated = try await store.checkViewingChanges { cursor in
      #expect(cursor == "oldest")
      return reply
    }
    #expect(updated && store.preview == nil)
    #expect(cache.read(client, library: "anime", clip: clip).isEmpty)
    #expect(store.viewingTask([clip.id]) != original)
    #expect(other.viewingTask([clip.id]) == otherPage)
    #expect(ViewingChanges.shared.revision(address) == original.revision + 1)
  }

  @Test @MainActor func remoteCompletionBypassesRecentHomeReadWithoutDuplicatePolling() async throws
  {
    let client = shelfEndpoint()
    let defaults = try #require(UserDefaults(suiteName: client.address))
    defer { defaults.removePersistentDomain(forName: client.address) }
    var reads = 0
    let store = ShelfStore(client: client, storage: defaults) { request in
      #expect(request.action == "home")
      reads += 1
      return .with { $0.continuing = reads == 1 ? ["episode4"] : [] }
    }
    let now = ContinuousClock.now
    store.now = { now }
    _ = try await store.checkViewingChanges { _ in WatchReply() }
    await store.loadHome()
    await store.loadHome()
    #expect(reads == 1 && store.data.continuing == ["episode4"])
    let changed = try await store.checkViewingChanges { _ in
      let duplicate = try await store.checkViewingChanges { _ in
        Issue.record("Two windows started the same progress check")
        return WatchReply()
      }
      #expect(!duplicate)
      return .with { $0.count = 1 }
    }
    #expect(changed)
    await store.loadHome()
    #expect(reads == 2 && store.data.continuing.isEmpty)
  }

  @Test @MainActor func playlistRefreshesCurrentEntryAndTimeWithUnchangedMembership() async {
    let client = shelfEndpoint()
    var first = shelfClip("4")
    let next = shelfClip("5")
    var list = Playlist.new([first.id, next.id])
    let store = ShelfStore(client: client) { _ in .with { $0.playlists = [list] } }
    await store.loadHome()
    #expect(list.playTitle(first) == "播放")
    first.progress.position = 836
    #expect(list.playTitle(first) == "继续播放 · 13:56")
    #expect(list.subtitle(first).contains("13:56"))
    list.currentID = next.id
    ViewingChanges.shared.playbackSaved(client.address)
    await store.loadHome()
    #expect(store.data.playlists.first?.currentID == next.id)
    first.progress.watched = true
    #expect(list.playTitle(first) == "播放" && list.subtitle(first).contains("已看"))
  }
#endif
