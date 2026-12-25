#if os(macOS)
  import MyMediaAPI
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  private func librarySamples() -> [Mymedia_V1_Library] {
    ["series", "anime", "movie", "documentary", "video"].map { kind in
      .with {
        $0.kind = kind
        $0.id = UUID().uuidString
        $0.name = kind
      }
    }
  }

  private func libraryClips() -> [Clip] {
    ["Alpha", "Beta", "Charlie"].enumerated().map { index, title in
      .with {
        $0.id = UUID().uuidString.lowercased()
        $0.title = title
        $0.series = title
        $0.episode = String(index + 1)
        $0.season = String(index == 2 ? 2 : 1)
        $0.path = "/sample/" + title + ".mp4"
        $0.playable = true
      }
    }
  }

  @MainActor private func isolatedClient() -> PlaybackClient {
    PlaybackClient(address: "file:///offline-" + UUID().uuidString)
  }

  @Test @MainActor func libraryTilesAndCompactSearchRespectSelection() async throws {
    let client = isolatedClient()
    let libraries = librarySamples()
    let selected = libraries[0]
    let search = CatalogSearch(
      client: client, selected: selected, libraries: libraries, library: .constant(selected.id),
      search: "", phoneSearch: true)
    try await render(
      NavigationStack {
        VStack {
          LibraryTiles(client: client, libraries: libraries, counts: nil)
          search
        }
      })
    #expect(search.library == selected.id)
    #expect(try WelcomeConnection.endpoint("nas.local:8787") == "http://nas.local:8787")
  }

  @Test @MainActor func expandedLibraryAndPhoneResultsKeepTitlesInOrder() async throws {
    let client = isolatedClient()
    let clips = libraryClips()
    var pages = CatalogPages()
    pages.receive(.with { $0.items = clips })
    let query = CatalogQuery.libraryWall("series", kind: "series", rules: CatalogRules())
    #expect(query.wallItems(clips, kind: "series").map(\.title) == clips.map(\.title))
    for expanded in [true, false] {
      let browser = CatalogBrowser(
        client: client, kind: "series", query: query, sectionName: "剧集",
        expanded: expanded, phoneSearch: true, pages: pages, loading: false)
      try await render(NavigationStack { browser })
    }
    let search = CatalogBrowser(
      client: client, kind: "series", query: .workSearch("海", library: nil),
      sectionName: "搜索", expanded: true, phoneSearch: true, pages: pages, loading: false)
    let library = CatalogBrowser(client: client, kind: "series", query: query, expanded: true)
    #expect(library.usesPosterGrid && search.usesPosterGrid)
    #expect(library.query.orderPostersByTitle && search.query.orderPostersByTitle)
    try await render(NavigationStack { search })
    let keys = PosterIndex(clips).keys
    #expect(keys.count == 3)
    for selection in [0, 1, 2] {
      try await render(
        PosterIndexRail(keys: keys, jump: { _ in }, selection: selection)
          .frame(width: 32, height: 160))
    }
  }

  @Test @MainActor func compactConnectionDisplaysRunningAndFailedScans() async throws {
    let running = ScanTask(
      .with {
        $0.id = "1"
        $0.library = "电影"
        $0.status = "running"
        $0.completedRoots = 1
        $0.totalRoots = 2
        $0.etaSeconds = 30
      })
    let failed = ScanTask(
      .with {
        $0.id = "2"
        $0.library = "剧集"
        $0.status = "failed"
        $0.reason = "路径离线"
      })
    let name = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: name))
    defer { defaults.removePersistentDomain(forName: name) }
    try await render(
      ConnectionView(compact: true, rows: [running, failed]).defaultAppStorage(defaults))
    #expect(defaults.string(forKey: "server") == nil)
    let settings = ViewingSettings(client: isolatedClient(), search: "不存在的类别")
    try await render(settings)
    try await render(
      NavigationStack {
        Form {
          settings.themeButton
          settings.devices
        }
      })
  }

  @Test @MainActor func offlinePlaybackDiagnosisAndCustomDownloadSelection() async throws {
    let client = isolatedClient()
    let clips = libraryClips()
    let player = PlayerModel(client: client, downloads: nil)
    defer { player.close() }
    let selection = DownloadSelection(
      clip: clips[0], episodes: clips, client: client, scope: .custom
    ) { _ in }
    let items = selection.selection(for: .custom, preferred: clips[0], custom: [clips[1].id])
    #expect(items.map(\.id) == [clips[1].id])
    try await render(
      VStack {
        CurrentOutput(player: player)
        selection
      })
    #expect(player.info == nil)
  }

  @Test @MainActor func playlistSearchFailurePreservesSelections() async throws {
    let client = isolatedClient()
    let store = ShelfStore.shared(client)
    var list = Playlist.new([UUID().uuidString.lowercased()])
    list.title = String(repeating: "剧", count: 101)
    #expect(!list.valid)
    try await render(PlaylistEditor(store: store, list: list))
    let search = PlaylistSearch(
      store: store, included: Set(list.items),
      add: { _ in
        Issue.record("离线搜索不应添加影片")
      }, term: "离线")
    try await render(search)
    #expect(search.included == Set(list.items))
  }

  @Test @MainActor func mediaActionsAdaptToThemeAndWidth() throws {
    var style = AppearanceSettings()
    #expect(style.accentInk(.light) == .white)
    #expect(style.accentInk(.dark) == .black)
    style.tint = [0.04, 0.08, 0.18]
    #expect(style.accentInk(.dark) == .white)
    style.tint = [0.95, 0.8, 0.24]
    #expect(style.accentInk(.light) == .black)
    for width: CGFloat in [132, 240, 420] {
      let view = PlayPill(title: "继续播放 第 12 集 · 01:25:00")
        .frame(width: width).environment(\.cinemaStyle, style)
      let image = try #require(ImageRenderer(content: view).cgImage)
      #expect(image.width == Int(width))
      #expect(image.height >= 44)
    }
  }

  @Test @MainActor func bannerAndLongSynopsisFitNarrowLayouts() async throws {
    let client = isolatedClient()
    var clips = libraryClips()
    clips[0].fields = [
      .with {
        $0.key = "backdrop"
        $0.value = "/images/banner.webp"
      }
    ]
    let art = CinemaImage(client: client, item: clips[0], extensionHeight: 50, blend: 0.5)
    let text = String(repeating: "这是一段长简介。", count: 20)
    try await render(
      VStack {
        art.extended(Image(systemName: "film"), size: CGSize(width: 320, height: 180))
        PlayPill(title: "继续播放")
        DetailSynopsis(text: text).frame(width: 220)
        DetailSynopsis(text: text, expanded: true).frame(width: 320)
      })
    try await render(
      FeatureBanner(store: ShelfStore.shared(client), items: clips)
        .environment(\.scenePhase, .active))
    #expect(clips[0].backdrop(client)?.lastPathComponent == "banner.webp")
  }

  @Test @MainActor func playlistDestinationOffersSeasonAndSeriesWithoutChangingLibrary()
    async throws
  {
    let clips = libraryClips()
    let selection = PlaylistSelection(item: clips[0], episodes: clips)
    #expect(selection.current == [clips[0].id])
    #expect(Set(selection.season) == Set(clips.prefix(2).map(\.id)))
    #expect(Set(selection.series) == Set(clips.map(\.id)))
    let client = isolatedClient()
    let store = ShelfStore(client: client) { _ in ShelfData() }
    try await render(PlaylistDestination(store: store, selection: selection))
    #expect(store.pending.isEmpty && store.data.playlists.isEmpty)
    try await render(
      VStack {
        ShelfActions(client: client, item: clips[0], episodes: clips, compact: false)
        ShelfActions(client: client, item: clips[0], episodes: clips, detailBar: true)
      })
  }

  @Test @MainActor func playlistSearchShowsMatchingLibraryItems() async throws {
    let env = ProcessInfo.processInfo.environment
    guard let address = env["MYMEDIA_UI_PREVIEW_URL"],
      let identifier = env["MYMEDIA_UI_PREVIEW_ITEM"]
    else { return }
    let client = PlaybackClient(address: address)
    let clip = try #require(try await client.clips([identifier]).first)
    let term = clip.series.isEmpty ? clip.title : clip.series
    #expect(!term.isEmpty)
    let store = ShelfStore.shared(client)
    try await render(
      PlaylistSearch(
        store: store, included: [identifier],
        add: { _ in
          Issue.record("已有条目不应重复添加")
        }, term: term))
    try await render(PlaylistRow(store: store, list: Playlist.new([identifier]), featured: true))
  }
#endif
