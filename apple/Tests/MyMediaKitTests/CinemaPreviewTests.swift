import Foundation
import MyMediaAPI
import SwiftUI
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
#endif

#if os(macOS)
  @MainActor private func previewDownloads(_ client: PlaybackClient, clip: Clip) async throws {
    let address = client.address
    let env = ProcessInfo.processInfo.environment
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

  }
  @MainActor private func previewPanels(_ client: PlaybackClient) async throws {
    let address = client.address
    let env = ProcessInfo.processInfo.environment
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

  }
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_UI_PREVIEW_URL"] != nil))
  @MainActor func previewLibraryNavigation() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_UI_PREVIEW_URL"])
    let client = PlaybackClient(address: address)
    let id = try #require(env["MYMEDIA_UI_PREVIEW_ITEM"])
    let clip = try #require(try await client.clips([id]).first)
    try await previewDownloads(client, clip: clip)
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
    try await previewPanels(client)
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
  #expect(HomeRow(.recent).episodeEntry == .arrival)
  #expect(HomeRow(.favorites).episodeEntry == .work)
}

@Test func continuingKeepsFeaturedEpisodesAndServerOrder() {
  var clip = Clip()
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
  data.updated = ["a", "c"]
  #expect(HomeRow(.featured).visible(data, clips: clips) == [clip, other])
  #expect(row.visible(data, clips: clips) == [clip, copy, other])
  data.updated.reverse()
  #expect(row.visible(data, clips: clips) == row.visible(data, clips: clips, expanded: true))
  data.continuing = ["a"]
  #expect(row.visible(data, clips: clips) == [clip])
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
  #expect(CreditIndex(item).castRole(person) == "饰 林遥")
  #expect(CreditIndex(item).cast == [person])
  var dubbed = item
  dubbed.fields[1].value = "Lent (voice)"
  dubbed.fields[2].value = #"[{"id":"42","name":"陈舟","role":"actors","character":"Lent (voice)"}]"#
  #expect(CreditIndex(dubbed).cast == [person])
  #expect(CreditIndex(dubbed).castRole(person) == "配音 · Lent")
  dubbed.fields.removeFirst()
  #expect(CreditIndex(dubbed).cast.isEmpty)
  #if os(macOS)
    let store = ShelfStore(client: PlaybackClient(address: "file:///cast-fixture"))
    try await render(NavigationStack { CastStrip(store: store, item: item) })
  #endif
  item.locked = ["characters"]
  #expect(CreditIndex(item).castRole(person) == "演员")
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
    "nas:", "nas:999999999999999999999", "nas:abc", "user:pass@nas", "https://nas?key=1",
    "nas#fragment",
  ] {
    #expect(throws: URLError.self) { try WelcomeConnection.endpoint(invalid) }
  }
}

@Test @MainActor func welcomeRetriesTransientLookupAndExplainsTLSFailure() async {
  let connection = WelcomeConnection()
  var calls = 0
  let endpoint = "https://nas.example"
  let result = await connection.check(endpoint) { target in
    calls += 1
    #expect(target == endpoint)
    if calls == 1 { throw URLError(.cannotFindHost) }
    return ServiceStatus(.with { $0.initialized = true })
  }
  #expect(result == endpoint && calls == 2 && connection.message.isEmpty)
  let rejected = await connection.check(endpoint) { _ in
    calls += 1
    throw URLError(.serverCertificateUntrusted)
  }
  #expect(rejected == nil && calls == 3 && connection.message.contains("证书"))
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
    for horizontal in [160, 20] {
      for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        let event = try #require(
          NSEvent.mouseEvent(
            with: type, location: NSPoint(x: horizontal, y: 160),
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
      #expect(closures == (horizontal == 160 ? 0 : 1))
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
    let service = try SystemRPC(address)
    let libraries = try await service.listLibraries(request: .init()).libraries
    let library = try #require(libraries.first { ["anime", "series"].contains($0.kind) })
    let query = CatalogQuery.desktopLibrary(library.id, kind: library.kind, rules: CatalogRules())
    var pages = CatalogPages()
    pages.receive(try await service.catalog(request: pages.request(query)))
    while !pages.next.isEmpty {
      let cursor = pages.next
      let batch = try await service.catalog(request: query.request(after: cursor))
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

#if os(macOS)
  @Test @MainActor func adaptiveSettings() async throws {
    let client = PlaybackClient(address: "file:///adaptive-settings")
    for (width, height) in [(560, 410), (960, 760)] {
      try await render(
        SettingsOverlay(client: client, close: {})
          .frame(width: CGFloat(width), height: CGFloat(height))
          .environment(\.colorScheme, .light),
        snapshot: ProcessInfo.processInfo.environment["MYMEDIA_SETTINGS_\(width)"])
    }
  }
#endif
