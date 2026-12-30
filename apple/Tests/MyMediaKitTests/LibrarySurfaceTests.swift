#if os(macOS)
  import MyMediaAPI
  import Foundation
  import MyMediaUI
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
    var clips = libraryClips()
    clips[1].series = clips[0].series
    let player = PlayerModel(client: client, downloads: nil)
    defer { player.close() }
    let selection = DownloadSelection(
      clip: clips[0], episodes: clips, client: client, scope: .custom
    ) { _ in }
    let items = selection.selection(
      for: .custom, preferred: clips[0], custom: [clips[1].id, clips[2].id])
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
    #expect(MediaPalette.ink(for: style.tint, scheme: .light) == .white)
    #expect(MediaPalette.ink(for: style.tint, scheme: .dark) == .black)
    style.tint = [0.04, 0.08, 0.18]
    #expect(MediaPalette.ink(for: style.tint, scheme: .dark) == .white)
    style.tint = [0.95, 0.8, 0.24]
    #expect(MediaPalette.ink(for: style.tint, scheme: .light) == .black)
    for width: CGFloat in [132, 240, 420] {
      let view = MediaPlayLabel("继续播放 第 12 集 · 01:25:00")
        .frame(width: width).mediaAppearance(style)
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
        MediaPlayLabel("继续播放")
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

#if os(macOS)
  @Test @MainActor func sharedButtonsKeepThemeContrastAndHitArea() throws {
    for scheme in [ColorScheme.light, .dark] {
      for rgb in [[0.0, 0, 0], [1.0, 1, 1]] {
        let white = rgb[0] == 1
        #expect(MediaPalette.ink(for: rgb, scheme: scheme) == (white ? Color.black : .white))
        let button = Button("保存") {}.buttonStyle(MediaButtonStyle(.primary))
          .environment(\.mediaTint, rgb).environment(\.colorScheme, scheme)
        let image = try #require(ImageRenderer(content: button).cgImage)
        #expect(image.height >= 34)
        let bitmap = NSBitmapImageRep(cgImage: image)
        let sample = try #require(bitmap.colorAt(x: 8, y: image.height / 2)?.usingColorSpace(.sRGB))
        #expect(white ? sample.redComponent > 0.9 : sample.redComponent < 0.1)
      }
    }
    #expect(MediaPalette.link([1, 1, 1], scheme: .light) == MediaPalette.tint(.light))
    #expect(MediaPalette.link([0, 0, 0], scheme: .dark) == MediaPalette.tint(.dark))
    for kind in [MediaButtonStyle.Kind.secondary, .capsule, .icon, .inline] {
      let button = Button("测试", systemImage: "heart") {}.buttonStyle(MediaButtonStyle(kind))
      let enabled = try #require(ImageRenderer(content: button).cgImage)
      let disabled = try #require(ImageRenderer(content: button.disabled(true)).cgImage)
      #expect(enabled.height == disabled.height)
      #expect(enabled.width == disabled.width)
      #expect(enabled.height >= (kind == .inline ? 24 : 34))
    }
  }

  @Test @MainActor func sharedProgressAndCardsRespectNarrowBounds() throws {
    for (fraction, expected) in [(Double.nan, 0.0), (-0.1, 0), (1.01, 1), (0.25, 0.25)] {
      let progress = MediaProgress(fraction, overlay: true)
      let image = try #require(ImageRenderer(content: progress.frame(width: 200)).cgImage)
      #expect(image.width == 200 && image.height == 4)
      let bitmap = NSBitmapImageRep(cgImage: image)
      let pixels = (0..<200).filter { (bitmap.colorAt(x: $0, y: 2)?.alphaComponent ?? 0) > 0.9 }
      #expect(pixels.count == Int(expected * 200))
    }
    for width: CGFloat in [240, 320, 640] {
      let view = VStack {
        MediaLinkLabel(
          "家庭媒体库", icon: "server.rack", value: String(repeating: "地址", count: 50), chevron: true
        )
        .mediaCard()
        MediaPlayLabel("继续播放 第 12 集 · 01:25:00")
      }.frame(width: width)
      let image = try #require(ImageRenderer(content: view).cgImage)
      #expect(image.width == Int(width))
      #expect(image.height >= 78)
    }
  }
#endif

#if os(macOS)
  @Test @MainActor func sharedMetersClampInvalidLiveProgress() throws {
    for (fraction, expected) in [(Double.nan, 0), (-1, 0), (0.25, 50), (1.2, 200)] {
      let meter = MediaMeter(fraction, accent: .white).frame(width: 200)
      let bitmap = NSBitmapImageRep(cgImage: try #require(ImageRenderer(content: meter).cgImage))
      let filled = (0..<200).filter { (bitmap.colorAt(x: $0, y: 2)?.alphaComponent ?? 0) > 0.5 }
      #expect(abs(filled.count - expected) <= 2)
      let ring = MediaMeter(fraction, accent: .white, ring: true).frame(width: 24, height: 24)
      #expect(ImageRenderer(content: ring).cgImage != nil)
    }
  }

  @Test @MainActor func emptyListsRenderContentInMiddleOfWindow() async throws {
    let client = isolatedClient()
    for page in [
      AnyView(MovieSetDirectory(client: client, groups: [])),
      AnyView(RejectedProgress(client: client)),
    ] {
      let bounds = CGRect(x: 0, y: 0, width: 620, height: 480)
      let host = NSHostingView(rootView: page.environment(\.colorScheme, .light))
      let window = NSWindow(
        contentRect: bounds, styleMask: .borderless, backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = host
      defer { window.close() }
      window.setContentSize(bounds.size)
      host.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(180))
      let bitmap = try #require(host.bitmapImageRepForCachingDisplay(in: bounds))
      host.cacheDisplay(in: bounds, to: bitmap)
      let midX = bitmap.pixelsWide / 2
      let midY = bitmap.pixelsHigh / 2
      var ink = 0
      for row in stride(from: midY - 120, to: midY + 120, by: 2) {
        for column in stride(from: midX - 120, to: midX + 120, by: 2) {
          if let pixel = bitmap.colorAt(x: column, y: row),
            pixel.alphaComponent > 0.5 && pixel.redComponent < 0.65
          {
            ink += 1
          }
        }
      }
      #expect(ink > 20)
    }
  }

  @Test @MainActor func settingsSummaryMovesBelowTitleWhenSpaceRunsOut() throws {
    let link = MediaLinkLabel("手势与控制", icon: "hand.tap", value: "快退 120 秒 · 快进 15 秒")
    func height(_ width: CGFloat) throws -> Int {
      let image = try #require(ImageRenderer(content: link.frame(width: width)).cgImage)
      #expect(image.width == Int(width))
      return image.height
    }
    let wide = try height(420)
    let narrow = try height(180)
    #expect(wide == 34)
    #expect(narrow > wide)
  }

  @Test @MainActor func meterHasVisibleRemainderOnLightCards() throws {
    let meter = MediaMeter(0.25, accent: MediaPalette.tint(.light))
      .frame(width: 200).background(Color.white)
    let bitmap = NSBitmapImageRep(cgImage: try #require(ImageRenderer(content: meter).cgImage))
    let start = try #require(bitmap.colorAt(x: 20, y: 2))
    let track = try #require(bitmap.colorAt(x: 180, y: 2))
    #expect(track.redComponent < 0.95)
    #expect(start.redComponent < track.redComponent - 0.2)
  }

  @Test @MainActor func panelContentMatchesBackgroundWhenWindowUsesOppositeScheme() throws {
    for dark in [true, false] {
      var style = AppearanceSettings()
      style.appearance = dark ? .dark : .light
      let panel = Color.primary.frame(width: 12, height: 12)
        .padding(12).mediaPanelTheme().mediaAppearance(style)
        .environment(\.colorScheme, dark ? .light : .dark)
      let bitmap = NSBitmapImageRep(cgImage: try #require(ImageRenderer(content: panel).cgImage))
      let ink = try #require(bitmap.colorAt(x: 18, y: 18))
      let surface = try #require(bitmap.colorAt(x: 2, y: 2))
      #expect(abs(ink.redComponent - surface.redComponent) > 0.7)
    }
  }

  @Test @MainActor func favoritesCenterWithinLeadingCards() throws {
    for width in [290, 640] {
      let card = VStack(alignment: .leading) {
        MediaFavoritesEmptyState()
      }.frame(width: CGFloat(width), alignment: .leading)
      let preview = card.environment(\.colorScheme, .light).background(Color.white)
      let bitmap = NSBitmapImageRep(cgImage: try #require(ImageRenderer(content: preview).cgImage))
      // Measure the heart above the text so punctuation and line breaks do not skew the bounds.
      let columns = (0..<bitmap.pixelsWide).filter { column in
        (0..<(bitmap.pixelsHigh / 2)).contains { row in
          (bitmap.colorAt(x: column, y: row)?.redComponent ?? 1) < 0.95
        }
      }
      let left = try #require(columns.first)
      let right = bitmap.pixelsWide - 1 - (try #require(columns.last))
      #expect(abs(left - right) <= 2)
    }
  }

  @Test @MainActor func paginationHidesOnlyWhenNoOtherPagesExist() {
    for (offset, more) in [(0, false), (0, true), (50, true), (100, false)] {
      let pager = MediaPager(offset: .constant(offset), more: more, pageSize: 50)
      let host = NSHostingView(rootView: pager.frame(width: 300))
      #expect((host.fittingSize.height > 0) == (offset > 0 || more))
    }
  }
#endif
