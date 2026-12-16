import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
#endif

@Test @MainActor func cinemaTitlesAndImagesRespectSource() throws {
  let client = PlaybackClient(address: "http://127.0.0.1:1/media")
  #expect(CinemaAppearance.light.scheme == .light)
  #expect(CinemaAppearance.dark.scheme == .dark)
  #expect(CinemaAppearance.system.scheme == nil)
  #expect(Cinema.tint(.light) != Cinema.tint(.dark))
  #expect(Cinema.surface(.light) != Cinema.surface(.dark))
  var item = Clip()
  item.title = "深海"
  item.fields = [
    .with {
      $0.key = "date"
      $0.value = "2026-12-10"
    },
    .with {
      $0.key = "genres"
      $0.value = "动画"
    },
    .with {
      $0.key = "backdrop"
      $0.value = "/images/banner.webp"
    },
  ]
  #expect(item.cinemaMetadata == "2026  ·  动画")
  #expect(item.backdrop(client)?.absoluteString == "http://127.0.0.1:1/media/images/banner.webp")
  item.fields[2].value = "https://unknown.invalid/image.jpg"
  #expect(item.backdrop(client) == nil)
  item.fields[2].value = "https://image.tmdb.org/t/p/w500/example.jpg"
  #expect(item.backdrop(client)?.path == "/t/p/w1280/example.jpg")
  item.progress.position = 3
  item.progress.duration = 124
  let card = HomeTile(item: item, client: client, resume: true)
  #expect(card.caption == "剩余 3 分钟")
  #expect(HomeTile(item: item, client: client, resume: false).caption == "2026")
  item.episode = "4"
  item.season = "2"
  let arrival = HomeTile(item: item, client: client, resume: false, arrival: true)
  #expect(arrival.caption == "更新至第 4 集")
  var work = HomeTile(item: item, client: client, resume: false, libraryWork: true)
  #expect(work.caption == "2026")
  work.summary = WorkSummary(
    seasons: 2, episodes: 23, specials: 2, watched: 4, missing: 1, upcoming: nil,
    fresh: false, versions: 1)
  #expect(work.caption == "2026 · 2 季 · 23 集")
}

#if os(macOS)
  @Test @MainActor func welcomeValidatesBeforeStoringAddress() async {
    let state = WelcomeConnection()
    let url = "http://127.0.0.1:8787/server/"
    #expect(await state.check("bad host") == nil)
    #expect(!state.message.isEmpty && !state.busy)
    let failed = await state.check(url) { _ in throw URLError(.timedOut) }
    #expect(failed == nil && !state.message.isEmpty)
    for databaseState in ["unconfigured", "unavailable", "connected"] {
      let target = await state.check(url) { _ in
        #expect(state.busy)
        let duplicate = await state.check(url)
        #expect(duplicate == nil)
        return ServiceStatus(.with { $0.database = databaseState })
      }
      #expect(target == nil && !state.busy)
      if databaseState == "unavailable" {
        #expect(state.setup == nil)
      } else {
        #expect(state.setup?.path == "/server/setup")
      }
    }
    state.reset()
    #expect(state.setup == nil && state.message.isEmpty)
  }

  @Test @MainActor func macStartsWithALocalConnection() async throws {
    #expect(try MacWelcome.endpoint(" http://127.0.0.1:8787/ ") == "http://127.0.0.1:8787")
    #expect(throws: URLError.self) { try MacWelcome.endpoint("file:///private/data") }
    #expect(throws: URLError.self) { try MacWelcome.endpoint("https://name:password@local") }
    try await render(
      MacWelcome(), snapshot: ProcessInfo.processInfo.environment["MYMEDIA_WELCOME_PROOF"])
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func cinemaNavigationAndProgramDetails() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let client = PlaybackClient(address: address)
    let welcome = WelcomeConnection()
    #expect(await welcome.check(address) == address)
    let shell = MediaShell(address: address)
    let mediaID = try #require(env["MYMEDIA_ITEM"])
    var clip = try #require(try await client.clips([mediaID]).first)
    clip.fields = [
      .with {
        $0.key = "original"
        $0.value = "Orbit"
      },
      .with {
        $0.key = "summary"
        $0.value = "飞船在深空中进入轨道。"
      },
      .with {
        $0.key = "episodeSummary"
        $0.value = "第一集"
      },
      .with {
        $0.key = "actors"
        $0.value = "何星"
      },
      .with {
        $0.key = "date"
        $0.value = "2026-12-14"
      },
    ]
    clip.title = "轨道"
    try await render(shell, snapshot: env["MYMEDIA_HOME_PROOF"])
    for section in [
      MediaRoute.library, .favorites, .search, .downloads, .settings,
      .collection(clip.libraryID), .playlist("missing"),
    ] {
      try await render(shell.section(section))
    }
    try await render(
      NavigationStack { ClipDetail(client: client, library: clip.libraryID, clip: clip) })
    try await render(
      HomeCards(row: HomeRow(.continuing), store: ShelfStore.shared(client), items: [clip]))
    clip.title = "比夜空更远的星球与第一百零一次旅行"
    clip.thumbnail = ""
    try await render(
      FeatureBanner(store: ShelfStore.shared(client), items: [clip]).environment(
        \.dynamicTypeSize, .accessibility3
      ).environment(\.colorScheme, .light))
    clip.thumbnail = "/images/posters/sample.webp"
    try await render(FeatureBanner(store: ShelfStore.shared(client), items: [clip]))
  }
#endif

@Test @MainActor func appearanceSyncIsOptInAndSurvivesConflicts() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let mac = ThemeStore("nas", storage: storage)
  await mac.sync { _ in
    Issue.record("未启用同步时访问了服务器")
    return ThemeRevision()
  }
  var local = mac.settings
  local.radius = 18
  local.tint = [0, 0.5, 1]
  local.layout = "详情"
  local.sidebar.reverse()
  local.hidden.insert(.favorites)
  mac.save(local, enabled: true)
  await mac.sync { _ in throw URLError(.networkConnectionLost) }
  let restored = ThemeStore("nas", storage: storage)
  #expect(restored.enabled && restored.settings == local)
  #expect(!ThemeStore("different", storage: storage).enabled)
  var shared = ThemeRevision()
  await restored.sync { request in
    if let request {
      #expect(request.revision == 0)
      shared = ThemeRevision(revision: 1, settings: request.settings)
    }
    return shared
  }
  #expect(shared.settings == local)
  var phone = local
  phone.layout = "列表"
  shared = ThemeRevision(revision: 2, settings: phone)
  local.motion = false
  restored.save(local, enabled: true)
  await restored.sync { _ in shared }
  #expect(restored.remote == shared && restored.settings == local)
  restored.resolve(useLocal: true)
  await restored.sync { request in
    if let request {
      #expect(request.revision == 2)
      shared = ThemeRevision(revision: 3, settings: request.settings)
    }
    return shared
  }
  #expect(shared.settings == local)
  shared = ThemeRevision(revision: 4, settings: phone)
  await restored.sync { _ in shared }
  #expect(restored.settings == phone)
  #if os(macOS)
    try await render(ThemeEditor(store: restored))
  #endif
}

@Test func rejectsInvalidAppearance() {
  var phone = AppearanceSettings()
  phone.radius = -1
  #expect(!phone.valid)
  #expect(AppearanceSettings.posterColor(Data()) == nil)
}

@Test func detailLinksAndSimilarTitlesRespectWorkBoundaries() throws {
  let client = PlaybackClient(address: "http://127.0.0.1:1/media")
  var clip = Clip()
  clip.id = UUID().uuidString
  clip.series = "同系列"
  clip.title = "开篇"
  clip.playable = true
  #expect(clip.detailImage("https://image.tmdb.org.bad/t/p/w500/a", client: client) == nil)
  var next = clip
  next.id = "next"
  next.title = "续集"
  var other = next
  other.id = "other"
  other.series = "另外一部"
  #expect(Clip.relatedWorks([clip, next, other, other], excluding: clip).map(\.id) == ["other"])
}

@Test func homeBannerReflectsRealProgressAndQuality() {
  var clip = Clip()
  clip.playable = true
  clip.episode = "4"
  clip.technical = "HEVC · 3840 × 2160 · HDR10"
  #expect(clip.shelfQuality == "4K HDR")
  #expect(clip.shelfPlayTitle == "播放 第 4 集")
  clip.progress.position = 1102
  #expect(clip.shelfPlayTitle == "继续播放 第 4 集 · 18:22")
  clip.progress.position = 3719
  #expect(clip.shelfTime == "01:01:59")
  clip.progress.watched = true
  #expect(clip.shelfTime.isEmpty)
  clip.episode = ""
  clip.technical = "HEVC · 3840.0 秒"
  #expect(clip.shelfPlayTitle == "播放")
  #expect(clip.shelfQuality.isEmpty)
}

@Test func expandedShelfHonorsAvailabilityOrderAndDismissals() {
  var data = ShelfData()
  data.recent = ["b", "missing", "unavailable", "a"]
  let first = Clip.with {
    $0.id = "b"
    $0.playable = true
  }
  let last = Clip.with {
    $0.id = "a"
    $0.playable = true
  }
  let unavailable = Clip.with { $0.id = "unavailable" }
  let clips = ["b": first, "a": last, "unavailable": unavailable]
  var row = HomeRow(.recent)
  row.limit = 1
  #expect(row.visible(data, clips: clips) == [first])
  #expect(row.visible(data, clips: clips, expanded: true) == [first, unavailable, last])
  data.recent.removeFirst()
  #expect(row.visible(data, clips: clips, expanded: true) == [unavailable, last])
}

@Test func settingsSearchMatchesOnlyRelevantCategories() {
  #expect(ViewingPage.allCases.filter { $0.matches("  主题 ") } == [.theme])
  #expect(ViewingPage.allCases.allSatisfy { $0.matches(" ") })
  #expect(!ViewingPage.allCases.contains { $0.matches("不存在") })
}

@Test func libraryRoutesUseTheirOwnSearchField() {
  #expect(MediaRoute.library.hasSearchField)
  #expect(MediaRoute.collection("电影").hasSearchField)
  #expect(MediaRoute.search.hasSearchField)
  #expect(!MediaRoute.home.hasSearchField)
  #expect(!MediaRoute.smart(library: "电影", name: "高分").hasSearchField)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_UI_PREVIEW_URL"] != nil))
  @MainActor func previewLibraryNavigation() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_UI_PREVIEW_URL"])
    let client = PlaybackClient(address: address)
    let id = try #require(env["MYMEDIA_UI_PREVIEW_ITEM"])
    let clip = try #require(try await client.clips([id]).first)
    if let path = env["MYMEDIA_DOWNLOAD_GRID_PROOF"] {
      let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: root) }
      let downloads = try DownloadStore(directory: root)
      let row = try downloads.entry(address, clip: clip)
      row.size = 390_300_000
      row.received = row.size
      let file = try row.file(in: root)
      try Data().write(to: file)
      let handle = try FileHandle(forWritingTo: file)
      try handle.truncate(atOffset: UInt64(row.size))
      try handle.close()
      if clip.thumbnail.hasPrefix("/images/"), let server = URL(string: address) {
        row.poster = try await URLSession.shared.data(from: server.appending(path: clip.thumbnail))
          .0
      }
      try downloads.context.save()
      try await render(
        DownloadsView(client: client, store: downloads, embedded: true)
          .environment(\.colorScheme, .dark).tint(Cinema.accent), snapshot: path)
    }
    let shell = MediaShell(address: address)
    try await render(
      shell.environment(\.scenePhase, .active).environment(\.colorScheme, .dark),
      snapshot: env["MYMEDIA_HOME_PROOF"])
    try await render(
      NavigationStack { ClipDetail(client: client, library: clip.libraryID, clip: clip) }
        .environment(\.colorScheme, .dark).tint(Cinema.accent),
      snapshot: env["MYMEDIA_DETAIL_PROOF"])
    if let path = env["MYMEDIA_CATALOG_PROOF"] {
      try await render(
        MediaHome(address: address, initialLibrary: clip.libraryID)
          .environment(\.scenePhase, .active).environment(\.colorScheme, .light)
          .tint(Cinema.tint(.light)), snapshot: path)
    }
    if let directory = env["MYMEDIA_PANEL_PROOF"] {
      let name = UUID().uuidString
      let defaults = try #require(UserDefaults(suiteName: name))
      defer { defaults.removePersistentDomain(forName: name) }
      defaults.set(address, forKey: "server")
      for appearance in [CinemaAppearance.light, .dark] {
        var style = AppearanceSettings()
        style.appearance = appearance
        let scheme = try #require(appearance.scheme)
        let suffix = scheme == .dark ? "dark" : "light"
        let shelf = ShelfHome(address: address).environment(\.scenePhase, .active)
          .environment(\.cinemaStyle, style).environment(\.colorScheme, scheme)
        try await render(
          shelf.frame(width: scheme == .light ? 940 : 560, height: 780),
          snapshot: directory + "/shelf-" + suffix + ".png")
        let panels = VStack(spacing: 12) {
          ConnectionView(compact: true).mediaPanelTheme()
          PlaylistLibrary(store: ShelfStore.shared(client))
        }
        try await render(
          panels.defaultAppStorage(defaults).environment(\.cinemaStyle, style)
            .environment(\.colorScheme, scheme),
          snapshot: directory + "/panels-" + suffix + ".png")
        try await render(
          HomeLayout(rows: .constant(HomeRow.standard)).environment(\.cinemaStyle, style)
            .environment(\.colorScheme, scheme),
          snapshot: directory + "/editor-" + suffix + ".png")
      }
    }
    if let order = env["MYMEDIA_ORDER_PROOF"] {
      try await render(
        NavigationStack { WatchOrder(client: client, clip: clip) }
          .environment(\.colorScheme, .dark).tint(Cinema.accent), snapshot: order)
    }
    if let narrow = env["MYMEDIA_NARROW_DETAIL_PROOF"] {
      try await render(
        NavigationStack { ClipDetail(client: client, library: clip.libraryID, clip: clip) }
          .frame(width: 540, height: 740).environment(\.colorScheme, .light),
        snapshot: narrow)
    }
    try await render(shell.section(.personal).frame(width: 390))
    let personal = PersonalLibrary(client: client)
    let panels = PersonalLibrary.Panel.allCases
    #expect(Set(panels.map(\.id)).count == panels.count)
    for panel in panels {
      try await render(personal.destination(panel).frame(width: 390))
    }
    try await render(
      ViewingSettings(client: client).environment(\.colorScheme, .dark).tint(Cinema.accent),
      snapshot: env["MYMEDIA_SETTINGS_PROOF"])
  }
#endif

@Test func homeRoutesDistinguishExactEpisodesAndResuming() {
  var clip = Clip()
  clip.reason = "等待入库"
  #expect(clip.shelfPlayTitle == "等待入库")
  #expect(!HomeRow(.next).startsPlayback(clip))
  clip.playable = true
  #expect(HomeRow(.next).startsPlayback(clip))
  #expect(HomeRow(.continuing).startsPlayback(clip))
  #expect(!HomeRow(.today).startsPlayback(clip))
  #expect(HomeRow(.recent).exactEpisode)
  #expect(!HomeRow(.favorites).exactEpisode)
  var data = ShelfData()
  data.continuing = ["a", "b", "c"]
  clip.id = "a"
  clip.progress.session = "shared"
  var copy = clip
  copy.id = "b"
  var other = clip
  other.id = "c"
  other.progress.session = "another"
  let clips = ["a": clip, "b": copy, "c": other]
  let row = HomeRow(.continuing)
  #expect(row.visible(data, clips: clips, excluding: "a") == [other])
  #expect(row.visible(data, clips: clips, excluding: "") == [clip, copy, other])
}

@Test @MainActor func castStripLabelsUseVerifiedRoles() async throws {
  var item = Clip()
  item.provider = "tmdb"
  item.fields = [
    .with {
      $0.key = "actors"
      $0.value = "陈舟"
    },
    .with {
      $0.key = "characters"
      $0.value = "林遥"
    },
    .with {
      $0.key = "_credits"
      $0.value = #"[{"id":"42","name":"陈舟","role":"actors","character":"林遥"}]"#
    },
  ]
  let person = try #require(Favorite.people(item).first)
  #expect(person.castInitial == "陈")
  #expect(person.castRole(item) == "饰 林遥")
  #if os(macOS)
    let store = ShelfStore(client: PlaybackClient(address: "file:///cast-fixture"))
    try await render(NavigationStack { CastStrip(store: store, item: item) })
  #endif
  item.locked = ["characters"]
  #expect(person.castRole(item) == "演员")
}

#if os(macOS)
  @Test @MainActor func playbackSettingsRenderWithoutAConnectedServer() async throws {
    let name = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: name))
    defer { storage.removePersistentDomain(forName: name) }
    let client = PlaybackClient(address: "file:///offline-" + name)
    let theme = ThemeStore(client.address, storage: storage)
    for page in ViewingPage.allCases {
      try await render(
        ViewingSettings(client: client, page: page)
          .environment(\.themeStore, theme)
          .defaultAppStorage(storage),
        snapshot: page == .theme ? ProcessInfo.processInfo.environment["MYMEDIA_THEME_PROOF"] : nil)
    }
  }
#endif

@Test @MainActor func serverAddressesPreserveProtocolPortAndPlaybackPrefix() throws {
  for (input, expected) in [
    ("media.example.com", "http://media.example.com"),
    ("http://media.example.com:8080/", "http://media.example.com:8080"),
    (" HTTPS://nas.example.com:8443/media/// ", "https://nas.example.com:8443/media"),
    ("[::1]:8787", "http://[::1]:8787"),
  ] {
    let server = try WelcomeConnection.endpoint(input)
    #expect(server == expected)
    let playback = PlaybackClient(address: server)
    let media = try playback.mediaURL(.with { $0.url = "/play/session/movie" })
    #expect(media.absoluteString == expected + "/play/session/movie")
  }
  for invalid in [
    "", "https://", "ftp://nas", "https:/nas", "http://bad host", "nas:0", "nas:65536",
    "nas:", "nas:999999999999999999999", "nas:abc", "user:pass@nas", "https://nas?key=1", "nas#fragment",
  ] {
    #expect(throws: URLError.self) { try WelcomeConnection.endpoint(invalid) }
  }
}

@Test @MainActor func phoneWelcomeChecksTheAddressBeforeEnteringTheLibrary() async throws {
  let connection = WelcomeConnection()
  let input = " 192.168.1.10:8787/ "
  let result = await connection.check(input) { endpoint in
    #expect(endpoint == "http://192.168.1.10:8787")
    return ServiceStatus(
      .with {
        $0.initialized = true
        $0.database = "connected"
      })
  }
  #expect(result == "http://192.168.1.10:8787")
  #expect(try WelcomeConnection.endpoint("https://nas.local") == "https://nas.local")
  #expect(await connection.check("file:///tmp") == nil)
}

#if os(macOS)
  @Test @MainActor func macWindowFollowsThemeChangesWithoutReopening() async throws {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 960, height: 720),
      styleMask: .borderless, backing: .buffered, defer: false)
    let host = NSHostingView(rootView: WindowAppearance(selection: .dark))
    window.contentView = host
    defer { window.contentView = nil }
    for selection in [CinemaAppearance.dark, .light, .dark, .system] {
      host.rootView = WindowAppearance(selection: selection)
      host.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(100))
      switch selection {
      case .dark: #expect(window.appearance?.name == .darkAqua)
      case .light: #expect(window.appearance?.name == .aqua)
      case .system: #expect(window.appearance == nil)
      }
    }
  }
#endif

#if os(macOS)
  @Test @MainActor func settingsDismissOnlyOutsidePanel() async throws {
    var closures = 0
    let view = SettingsOverlay(client: PlaybackClient(address: "http://127.0.0.1:1")) {
      closures += 1
    }.environment(\.colorScheme, .dark).tint(Cinema.accent).frame(width: 960, height: 800)
    let host = NSHostingView(rootView: view)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 960, height: 800),
      styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    window.setFrameOrigin(NSPoint(x: -5000, y: -5000))
    window.orderFront(nil)
    defer {
      window.orderOut(nil)
      window.contentView = nil
    }
    host.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(150))
    if let path = ProcessInfo.processInfo.environment["MYMEDIA_SETTINGS_PROOF"] {
      let image = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
      host.cacheDisplay(in: host.bounds, to: image)
      let bytes = try #require(image.representation(using: .png, properties: [:]))
      try bytes.write(to: URL(fileURLWithPath: path))
    }
    for x in [160, 40] {
      for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        let event = try #require(
          NSEvent.mouseEvent(
            with: type, location: NSPoint(x: x, y: 160),
            modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
            pressure: 1))
        let target = try #require(host.hitTest(event.locationInWindow))
        if type == .leftMouseDown {
          target.mouseDown(with: event)
        } else {
          target.mouseUp(with: event)
        }
      }
      try await Task.sleep(for: .milliseconds(50))
      #expect(closures == (x == 160 ? 0 : 1))
    }
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_WALL_PROOF"] != nil))
  @MainActor func previewFullWorkWall() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_UI_PREVIEW_URL"])
    let client = PlaybackClient(address: address)
    let path = try #require(env["MYMEDIA_WALL_PROOF"])
    let service = try StatusClient.client(address)
    let libraries = try await service.listLibraries(request: .init()).result.get().libraries
    let library = try #require(libraries.first { ["anime", "series"].contains($0.kind) })
    let query = CatalogQuery.desktopLibrary(library.id, kind: library.kind, rules: CatalogRules())
    var pages = CatalogPages()
    pages.receive(try await service.catalog(request: pages.request(query)).result.get())
    while !pages.next.isEmpty {
      let cursor = pages.next
      let batch = try await service.catalog(request: query.request(after: cursor)).result.get()
      pages.append(batch, after: cursor)
    }
    let works = query.wallItems(pages.items, kind: library.kind)
    #expect(works.count == pages.items.count)
    try works.map { $0.series }.joined(separator: "\n").write(
      toFile: path + "/series.txt", atomically: true, encoding: .utf8)
    let store = ShelfStore.shared(client)
    await store.sync(home: true)
    let clips = await store.available(
      store.data.visibleFavorites.map(\.itemID).filter { !$0.isEmpty })
    let home = ShelfHome(
      store: store, rows: [.init(.libraryCards), .init(.pinned), .init(.favorites)],
      libraries: libraries,
      clips: Dictionary(clips.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first }))
    try await render(
      home.environment(\.colorScheme, .light).environment(\.scenePhase, .active),
      snapshot: path + "/cards.png")
    try await render(
      MediaHome(address: address, initialLibrary: library.id)
        .environment(\.colorScheme, .light).environment(\.scenePhase, .active),
      snapshot: path + "/wall.png")
  }
#endif
