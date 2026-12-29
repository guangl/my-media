import Foundation
import SwiftData
import SwiftUI
import Testing

@testable import MyMediaKit
@testable import MyMediaUI

@MainActor
struct PlaybackEntryTests {
  private let client = PlaybackClient(address: "file:///entry-tests")

  @Test func speedControlCanLeaveAndReenterDoubleSpeedEvenWhenPaused() throws {
    let clip = try item()
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: [clip], mode: "auto", model: model)
    model.paused = true
    model.setRate(2)
    #expect(PlaybackRateChoices.rates == [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2])
    #expect(screen.rateChoices.current == 2)
    screen.rateChoices.select(1.25)
    #expect(model.speed == 1.25 && model.effectiveRate == 0)
    model.paused = false
    screen.rateChoices.select(2)
    #expect(model.effectiveRate == 2 && model.feedback.message == "2×")
    screen.stepRate(0)
    #expect(model.effectiveRate == 1 && screen.rateChoices.current == 1)
  }

  private func item(_ kind: String = "anime", id: String = "second", playable: Bool = true) throws
    -> Clip
  {
    let json = """
      {"id":"\(id)","series":"测试","libraryKind":"\(kind)","episode":"2","playable":\(playable)}
      """
    return try Clip(jsonUTF8Bytes: Data(json.utf8))
  }

  // Render lazy children and navigation destinations separately. Rendering the
  // enclosing stack alone may never evaluate a required environment lookup.
  private func check(_ view: some View, sourceLocation: SourceLocation = #_sourceLocation) {
    let renderer = ImageRenderer(content: AnyView(view.frame(width: 390, height: 844)))
    #expect(renderer.cgImage != nil, sourceLocation: sourceLocation)
    // Unmount platform views during a SwiftUI update before the renderer deinitializes.
    renderer.content = AnyView(Color.clear.frame(width: 1, height: 1))
    _ = renderer.cgImage
  }

  @Test(arguments: ["movie", "series", "anime", "documentary", "music", "novel", "comic", ""])
  func libraryAndSearchWithoutHomeHost(_ library: String) throws {
    let store = ShelfStore(client: client)
    let items =
      try library.isEmpty ? [item(), item("movie", id: "film", playable: false)] : [item(library)]
    let query =
      library.isEmpty
      ? CatalogQuery.workSearch("测试", library: nil)
      : CatalogQuery(library: library, search: "", filter: "")
    var pages = CatalogPages()
    let records = try items.map { try $0.jsonString() }.joined(separator: ",")
    pages.receive(try .init(jsonUTF8Bytes: Data(#"{"items":[\#(records)]}"#.utf8)))
    #expect(pages.items == items)
    check(
      CatalogBrowser(
        client: client, kind: library, query: query, expanded: true,
        phoneSearch: library.isEmpty, pages: pages, loading: false))
    var row = HomeRow(.recent)
    check(ShelfPosterGrid(row: row, store: store, items: items, loading: false, library: library))
    row.grid = true
    check(HomeCards(row: row, store: store, items: items, library: library))
    for clip in items {
      if ["music", "novel", "comic"].contains(library) {
        check(LocalIndex(client: client, library: library, item: clip, kind: library))
      } else {
        check(ClipDetail(client: client, library: library, clip: clip))
      }
    }
  }

  @Test(arguments: [HomeSection.featured, .continuing, .next, .recent, .today, .unwatched])
  func homeAndExpandedCards(_ section: HomeSection) async throws {
    let clip = try item()
    let clips = ["second": clip]
    let row = HomeRow(section)
    let store = try await loadedStore()
    let items = row.visible(store.data, clips: clips)
    try #require(items.count == 1)
    #expect(row.startsPlayback(clip) == (section == .continuing || section == .next))
    let unavailable = try item(playable: false)
    #expect(!row.startsPlayback(unavailable))
    check(ShelfHome(store: store, rows: [row], clips: clips))
    check(ExpandedShelf(row: row, store: store, clips: clips))
    let cards = HomeCards(row: row, store: store, items: items)
    check(cards)
    #if os(iOS)
      check(cards.modifier(ShelfPlaybackHost(client: client)))
    #endif
    check(HomeCards(row: row, store: store, items: [unavailable]))
  }

  @Test func playbackWithAndWithoutHomeOwner() throws {
    let clip = try item()
    let button = ShelfPlayButton(client: client, clip: clip) { Text("播放") }
    check(button)
    let owner = ShelfPlayback()
    check(button.environment(owner))
    #expect(owner.selection == nil)
    check(DirectPlayback(client: client, clip: clip))
    check(PlaybackQueueView(client: client, rows: [clip], current: "second") { _ in })
    for entry in [EpisodeEntry.exact, .arrival, .work] {
      check(
        ClipDetail(client: client, library: "anime", clip: clip, entry: entry, episodes: [clip]))
    }
  }

  private func loadedStore() async throws -> ShelfStore {
    let json = """
      {"continuing":["second"],"updated":["second"],"nextUp":["second"],
       "today":["second"],"recent":["second"],"unwatched":["second"],
       "favorites":[{"kind":"work","name":"测试","itemId":"second"}],
       "playlists":[{"id":"list","title":"片单","items":["second"],"pinned":true}]}
      """
    let data = try ShelfData(jsonUTF8Bytes: Data(json.utf8))
    let suite = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: suite))
    defer { storage.removePersistentDomain(forName: suite) }
    let store = ShelfStore(client: client, storage: storage) { _ in data }
    await store.loadHome(force: true)
    try #require(store.data == data)
    return store
  }

  @Test func homeFavoritesUseTheSamePortraitAsTheProfile() async throws {
    let person = try Favorite(jsonUTF8Bytes: Data(#"{"kind":"person","name":"林远晴"}"#.utf8))
    #expect(person.favoritePortrait == .favoriteName("林远晴"))
    #expect(person.castInitial == "林")
    let linked = try Favorite(
      jsonUTF8Bytes: Data(
        #"{"kind":"person","name":"安德烈·亚历山大·佩特洛夫","tmdbPersonId":"42"}"#.utf8))
    #expect(linked.favoritePortrait == nil)
    let clip = try item()
    let work = Favorite.work(clip)
    #expect(work.favoritePortrait == nil)
    let suite = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: suite))
    defer { storage.removePersistentDomain(forName: suite) }
    for favorites in [[person], [linked, person], [work, person], [work]] {
      let entries = try favorites.map { try $0.jsonString() }.joined(separator: ",")
      let data = try ShelfData(jsonUTF8Bytes: Data(#"{"favorites":[\#(entries)]}"#.utf8))
      let store = ShelfStore(client: client, storage: storage) { _ in data }
      await store.sync()
      try #require(store.data.visibleFavorites == favorites)
      let row = HomeRow(.favorites)
      let cards = ShelfFavoriteLinks(store: store, row: row, clips: ["second": clip])
      check(cards)
      check(ShelfFavoriteLinks(store: store, row: row, clips: [:]))
      if favorites == [person] {
        check(
          CreditProfile(store: store, person: person, favoritePortrait: person.favoritePortrait))
        #if os(iOS)
          let section = VStack(alignment: .leading, spacing: 14) {
            MediaHeading("我的收藏")
            HomeFavoriteCard(client: client, favorite: person, item: nil)
          }.padding(20).frame(width: 390).background(MediaPalette.background)
            .environment(\.colorScheme, .dark)
          let renderer = ImageRenderer(content: section)
          renderer.scale = 3
          let image = try #require(renderer.uiImage)
          #expect(image.size.height >= 150)
          Attachment.record(try #require(image.pngData()), named: "home-favorite.png")
        #endif
      }
    }
  }

  @Test func personalLibraryAndSavedItems() async throws {
    let store = try await loadedStore()
    let clip = try item()
    check(PersonalLibrary(client: client))
    check(FavoriteLibrary(store: store, cards: ["second": clip]))
    check(PlaylistLibrary(store: store))
    let list = try Playlist(jsonUTF8Bytes: Data(#"{"id":"list","items":["second"]}"#.utf8))
    check(PlaylistEditor(store: store, list: list))
    check(PlaylistView(store: store, id: "list", clips: [clip]))
    check(
      PlayerScreen(client: client, clip: clip, episodes: [clip], mode: "auto", playlistID: "list"))
    let person = try Favorite(jsonUTF8Bytes: Data(#"{"kind":"person","name":"演员"}"#.utf8))
    check(CreditRows(client: client, person: person, role: "演员", items: [clip]))
    check(WatchOrder(client: client, clip: clip))
    check(DeepReview(client: client, clip: clip, mode: "auto"))
    check(
      PlayerScreen(client: client, clip: clip, episodes: [clip], mode: "auto", exactVersion: true))
    check(CachedEntry(client: client, clip: clip, mirror: nil).detail)
  }

  @Test func missingSeasonAndTitleDoNotLeaveDanglingSeparators() throws {
    var clip = try item()
    #expect(clip.display == "测试 · 第 2 集")
    #expect(clip.workLabel == "测试")
    clip = try Clip(jsonUTF8Bytes: Data(#"{"episode":"2"}"#.utf8))
    #expect(clip.display == "第 2 集")
    clip = try Clip(jsonUTF8Bytes: Data(#"{"title":"影片","season":"1","episode":"2"}"#.utf8))
    #expect(clip.display == "影片 · S1 E2")
  }

  @Test func movieCollection() throws {
    let json = """
      {"id":"set","title":"合集","poster":"","backdrop":"","summary":"",
       "hidden":false,"custom":true,"owned":1,"missing":0,"items":[
       {"key":"film","title":"影片","date":"","future":false,"versions":[
       {"id":"second","path":"film.mp4","playable":true}]}]}
      """
    let group = try JSONDecoder().decode(MovieSet.self, from: Data(json.utf8))
    let clip = try item("movie")
    let clips = ["second": clip]
    check(PlayerScreen(client: client, clip: clip, episodes: [clip], mode: "auto", movieSet: true))
    check(MovieSetContent(client: client, group: group, clips: clips, failed: false) {})
  }

  @Test func developmentSettingsIncludeGallery() {
    #if DEBUG
      #expect(ViewingPage.available.contains(.gallery))
    #endif
    let settings = ViewingSettings(client: client, page: .gallery)
    check(settings)
    check(settings.gallery)
  }

  @Test func phoneShortcuts() {
    for target in [PhoneActions.Destination.resume, .item("second"), .search("测试"), .downloads] {
      check(PhoneDestination(client: client, target: target))
    }
  }
}

extension PlaybackEntryTests {
  @Test(arguments: [ColorScheme.light, .dark])
  func migratedSettingsAndNavigation(_ scheme: ColorScheme) {
    #if os(iOS)
      check(PhoneWelcome().environment(\.colorScheme, scheme))
    #else
      check(MacWelcome().environment(\.colorScheme, scheme))
    #endif
    check(ConnectionView().environment(\.colorScheme, scheme))
    check(HomeLayout(rows: .constant(HomeRow.standard)).environment(\.colorScheme, scheme))
    check(ThemeEditor(store: ThemeStore(client.address)).environment(\.colorScheme, scheme))
    check(RejectedProgress(client: client).environment(\.colorScheme, scheme))
    let settings = ViewingSettings(client: client)
    check(settings.themeButton.environment(\.colorScheme, scheme))
    check(settings.gallery.environment(\.colorScheme, scheme))
  }

  @Test func emptyShelfSyncFailureReservesRoomForRetry() throws {
    let store = ShelfStore(client: client)
    let state = ShelfSyncState(store: store) { Text("空列表") }
    let initial = try #require(ImageRenderer(content: state.frame(width: 280)).cgImage)
    store.message = "未能同步媒体库。"
    let failure = try #require(ImageRenderer(content: state.frame(width: 280)).cgImage)
    #expect(failure.height > initial.height + 44)
    store.message = ""
    let recovered = try #require(ImageRenderer(content: state.frame(width: 280)).cgImage)
    #expect(recovered.height == initial.height)
  }

  @Test func emptyCatalogAndSavedPages() {
    let store = ShelfStore(client: client)
    check(EmptyLibrary(client: client))
    check(ShelfPosterGrid(row: HomeRow(.recent), store: store, items: [], loading: false))
    check(ShelfPosterGrid(row: HomeRow(.recent), store: store, items: [], loading: true))
    check(FavoriteLibrary(store: store))
    check(PlaylistLibrary(store: store))
    check(MovieSetDirectory(client: client, groups: []))
    check(MediaHome(address: client.address, searching: true, term: "不存在的片名"))
    for searching in [true, false] {
      check(CatalogFilters(lists: .constant(LibraryLists()), searching: searching))
    }
  }

  @Test func localStorageAndDownloadActionsDoNotSubmitOnRender() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    // SwiftUI may retain rendered views after this test removes its temporary files.
    let downloads = try DownloadStore(
      directory: root.appending(path: "downloads"),
      configuration: ModelConfiguration(isStoredInMemoryOnly: true, cloudKitDatabase: .none))
    let mirror = try LibraryMirror(
      directory: root.appending(path: "mirror"),
      configuration: ModelConfiguration(isStoredInMemoryOnly: true, cloudKitDatabase: .none))
    let clip = try item()
    var submitted = false
    check(DownloadsView(client: client, store: downloads))
    check(DownloadStorage(store: downloads, server: client.address))
    check(CachedLibrary(client: client, mirror: mirror))
    check(MirrorResults(client: client, mirror: mirror, term: "测试", reconnect: nil))
    for scope in [DownloadSelection.Scope.current, .season, .series, .custom] {
      check(
        DownloadSelection(clip: clip, episodes: [clip], scope: scope) { _ in submitted = true })
    }
    #expect(!submitted)
    #expect(downloads.revision == 0)
    #expect(try downloads.rows(client.address).isEmpty)
    #expect(try await mirror.status(client.address).count == 0)
  }

  @Test func detailActionsKeepSelectionAndDeletionPending() throws {
    let clip = try item()
    let model = DeletionFlow()
    model.begin(clip)
    var finished = false
    check(
      SourceDeletion(
        client: client, clip: clip, episodes: [clip], finished: { finished = true }, model: model))
    #expect(!finished && !model.busy && model.shown)
    #expect(model.plan == nil)
    #expect(model.selected == ["second"])
    check(VersionSelector(client: client, library: "anime", clip: clip, selected: .constant(nil)))
    check(DetailSynopsis(text: String(repeating: "简介内容", count: 120), expanded: true))
    let store = ShelfStore(client: client)
    check(PersonSearch(store: store, name: "演员"))
    check(CharacterSearch(store: store, name: "角色"))
    #expect(store.pending.isEmpty)
  }
}

extension PlaybackEntryTests {
  @Test func retryAndPreferenceControlsKeepStateUntilTapped() throws {
    let store = ShelfStore(client: client)
    var retries = 0
    let grid = ShelfPosterGrid(
      row: HomeRow(.recent), store: store, items: [],
      loading: false, retry: { retries += 1 })
    check(grid)
    #expect(retries == 0)
    var amount = 15
    let field = Binding(get: { amount }, set: { amount = $0 })
    check(SettingAmount("快进", field, 5...30, "秒", [5, 15, 30]))
    #expect(amount == 15)
    check(CaptionRateField(rate: .constant(1)))
    let clip = try item()
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    model.error = "无法连接服务器"
    let page = PlayerScreen(
      client: client, clip: clip, episodes: [clip], mode: "auto", model: model)
    check(page.screen)
    check(page.rateButton)
    #expect(model.error == "无法连接服务器")
  }
}

extension PlaybackEntryTests {
  @Test func homeEditorHidesBeforeHeadingsReachItAndReturnsAtTop() {
    for inset: CGFloat in [0, 62, 106] {
      #expect(ShelfHome.showsEditButton(offset: -inset, topInset: inset))
      #expect(!ShelfHome.showsEditButton(offset: 44 - inset, topInset: inset))
      #expect(!ShelfHome.showsEditButton(offset: 800, topInset: inset))
      #expect(ShelfHome.showsEditButton(offset: -inset - 20, topInset: inset))
    }
  }

  @Test func darkQueueMaintainsContrastWithSelectedRow() {
    for current in [true, false] {
      let color = PlaybackQueueView.rowInk(current: current).resolve(in: EnvironmentValues())
      let luminance =
        0.2126 * Double(color.linearRed) + 0.7152 * Double(color.linearGreen)
        + 0.0722 * Double(color.linearBlue)
      // White row highlight over the dark player surface.
      let alpha = current ? 0.14 : 0.04
      let gray = 0.095 * (1 - alpha) + alpha
      let background = pow((gray + 0.055) / 1.055, 2.4)
      #expect((luminance + 0.05) / (background + 0.05) >= 4.5)
    }
  }

  #if os(iOS)
    @Test func searchFieldReservesSpaceAboveResults() throws {
      for width: CGFloat in [320, 420] {
        let home = MediaHome(address: client.address)
        let view = home.phoneSearch { Color.red.frame(height: 160) }.frame(width: width)
        let image = try #require(ImageRenderer(content: view).cgImage)
        #expect(image.width == Int(width))
        #expect(image.height >= 160 + 44)
      }
    }

    @Test func longTitlesAndCastUseMoreRoomAtLargeSizes() throws {
      let title = DetailTitle(title: String(repeating: "暮色山海与远方的灯塔", count: 5))
      let normal = try #require(ImageRenderer(content: title.frame(width: 280)).cgImage)
      let large = try #require(
        ImageRenderer(content: title.frame(width: 280).dynamicTypeSize(.xxxLarge)).cgImage)
      #expect(normal.height > 80)
      #expect(large.height > normal.height)
      let person = try Favorite(
        jsonUTF8Bytes: Data(#"{"kind":"person","name":"Alexandra Grey"}"#.utf8))
      let card = CastCard(client: client, person: person, role: "配音 · 海边的旅人", liked: false)
      let portrait = try #require(ImageRenderer(content: card).cgImage)
      let expanded = try #require(ImageRenderer(content: card.dynamicTypeSize(.xxxLarge)).cgImage)
      #expect(portrait.width >= 108)
      #expect(expanded.width > portrait.width)
      #expect(expanded.height > portrait.height)
    }
  #endif

  #if os(macOS)
    @Test func desktopDetailTitlesGrowBeyondThreeLines() throws {
      let text = String(repeating: "穿过暮色山海与远方的灯塔，", count: 6)
      let title = DetailTitle(title: text)
      let episode = DesktopEpisodeTitle(title: text)
      for width: CGFloat in [280, 360] {
        let work = try #require(ImageRenderer(content: title.frame(width: width)).nsImage)
        let row = try #require(ImageRenderer(content: episode.frame(width: width)).nsImage)
        #expect(work.size.height > 5 * 24)
        #expect(row.size.height > 3 * 24)
      }
    }

    @Test func desktopCastReservesSpaceBeforeLongCreditsScrollIntoView() throws {
      func size(_ name: String, _ role: String) throws -> CGSize {
        var person = Favorite()
        person.name = name
        let card = CastCard(client: client, person: person, role: role, liked: false)
        return try #require(ImageRenderer(content: card).nsImage).size
      }
      let first = try size("张明", "演员")
      let next = try size("Alexandra Elizabeth Montenegro", "配音 · 海边的旅人和远方的灯塔守望者")
      #expect(first.width == next.width)
      #expect(abs(first.height - next.height) <= 1)
      #expect(first.height >= 102 + 4 * 14)
      #expect(first.width >= 140)
      #expect(try size("张明", "").height < first.height)
    }
  #endif
}
