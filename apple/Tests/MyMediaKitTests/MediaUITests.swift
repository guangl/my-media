import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit
@testable import MyMediaUI

#if os(macOS)
  import AppKit
#endif

@Test @MainActor func previewsRespectServerFiltersExpiryAndFreshPagination() throws {
  let home = HomePreview(libraries: [], counts: nil, clips: [:])
  #expect(home.valid())
  #expect(!home.valid(at: home.created + .seconds(120)))
  let cache = CatalogPreviewStore()
  let start = ContinuousClock.now
  let query = CatalogQuery(library: "a", search: "", filter: "")
  var page = Mymedia_V1_CatalogResponse()
  page.items = [.with { $0.id = "one" }]
  page.next = "old-cursor"
  cache.save(page, endpoint: "local", query: query, now: start)
  #expect(cache.read(endpoint: "other", query: query) == nil)
  let preview = try #require(cache.read(endpoint: "local", query: query))
  #expect(preview.next.isEmpty && preview.items == page.items)
  var changed = query
  changed.rules.order = "random"
  cache.save(page, endpoint: "local", query: changed)
  #expect(cache.read(endpoint: "local", query: changed) == nil)
  #expect(cache.read(endpoint: "local", query: query, now: start + .seconds(45)) == nil)
  for index in 0...6 {
    cache.save(page, endpoint: String(index), query: query, now: start + .seconds(index))
  }
  #expect(cache.read(endpoint: "0", query: query) == nil)
  cache.save(.init(), endpoint: "6", query: query)
  #expect(cache.read(endpoint: "6", query: query) == nil)
}

#if os(macOS)
  @Test @MainActor func artworkDecodesWithinBudgetAndKeepsVariantsSeparate() throws {
    let source = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: 512, pixelsHigh: 256,
      bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
      colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
    let data = try #require(source?.representation(using: .png, properties: [:]))
    let result = try ArtworkRequest.decode(data, pixels: 128)
    #expect(result.width == 128 && result.height == 64)
    #expect(throws: URLError.self) { try ArtworkRequest.decode(Data(), pixels: 128) }
    let url = URL(filePath: "/art")
    #expect(ArtworkRequest(url: url, pixels: 128).key != ArtworkRequest(url: url, pixels: 256).key)
  }

  @Test @MainActor func concurrentReadersShareDecodedArtwork() async throws {
    let url = URL(filePath: "/cover")
    let request = ArtworkRequest(url: url, pixels: 64)
    let store = ArtworkStore { _ in
      try await Task.sleep(for: .milliseconds(5))
      let context = try #require(
        CGContext(
          data: nil, width: 64, height: 64, bitsPerComponent: 8,
          bytesPerRow: 256, space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
      return try #require(context.makeImage())
    }
    async let first = store.load(request)
    async let second = store.load(request)
    let images = try await (first, second)
    #expect(images.0 === images.1)
    #expect(store.cached(request) === images.0)
    #expect(store.cached(ArtworkRequest(url: url, pixels: 128)) == nil)
  }

  @Test @MainActor func measureMediaNavigationAndWarmLibraryLayout() throws {
    let query = CatalogQuery(library: "bench", search: "", filter: "")
    let cache = CatalogPreviewStore()
    var page = Mymedia_V1_CatalogResponse()
    page.items = (0..<50).map { number in
      Clip.with {
        $0.id = String(number)
        $0.workKey = String(number)
        $0.title = "影片 \(number)"
      }
    }
    cache.save(page, endpoint: "bench", query: query)
    func scene(_ selected: Bool) -> some View {
      VStack {
        MediaNavigationLabel("动画电影", icon: "film", selected: selected, tint: .teal)
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 144))]) {
          ForEach(page.items.prefix(12), id: \.id) { clip in
            ArtworkFrame(aspect: 2 / 3, radius: 12) {
              Text(clip.title)
            }.overlay(alignment: .topTrailing) { MediaBadge("未看") }
          }
        }
      }.frame(width: 1000, height: 640)
    }
    let host = NSHostingView(rootView: scene(false))
    host.frame = NSRect(x: 0, y: 0, width: 1000, height: 640)
    let window = NSWindow(
      contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    var samples: [Double] = []
    for index in 0..<100 {
      let start = ContinuousClock.now
      guard let snapshot = cache.read(endpoint: "bench", query: query) else {
        throw URLError(.resourceUnavailable)
      }
      let items = query.wallItems(snapshot.items, kind: "anime")
      host.rootView = scene(index.isMultiple(of: 2))
      host.layoutSubtreeIfNeeded()
      let elapsed = start.duration(to: .now).components
      samples.append(Double(elapsed.seconds) * 1000 + Double(elapsed.attoseconds) / 1e15)
      #expect(items.count == 50)
    }
    samples.sort()
    print(
      "Warm layout ms p50=\(samples[49]) p95=\(samples[94]) max=\(samples[99])"
        + " over15=\(samples.filter { $0 > 15 }.count)"
    )
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_UI_PROBE"] != nil))
  @MainActor func measureCatalogAndPosterReuse() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_UI_PROBE"])
    let client = PlaybackClient(address: address)
    let request = CatalogQuery(
      library: "", search: try #require(env["MYMEDIA_UI_QUERY"]),
      filter: "", allLibraries: true
    ).request(after: "")
    var items: [Clip] = []
    for _ in 0..<6 {
      let start = ContinuousClock.now
      let response = try await StatusClient.client(address).catalog(request: request)
      print("Catalog RPC", start.duration(to: .now), response.items.count)
      items = response.items
    }
    let clip = try #require(items.first { $0.hasPoster })
    let endpoint = try #require(URL(string: address))
    let poster = ArtworkRequest(
      url: endpoint.appending(path: clip.artwork(width: 480)), pixels: 720)
    let start = ContinuousClock.now
    let image = try await ArtworkStore.shared.load(poster)
    print("Poster fetch and decode", start.duration(to: .now))
    let warm = ContinuousClock.now
    let reused = try await ArtworkStore.shared.load(poster)
    print("Decoded poster reuse", warm.duration(to: .now))
    #expect(image === reused)
    let libraries = try await StatusClient.client(address).listLibraries(request: .init()).libraries
    let library = try #require(libraries.first(where: { $0.id == clip.libraryID }))
    let previews = CatalogPreviewStore.shared
    await previews.prepareSidebar([library], address: address)
    let rules = LibraryLists.read(LibraryLists.key(address, library.id)).current
    let query = CatalogQuery.desktopLibrary(library.id, kind: library.kind, rules: rules)
    if query.rules.order != "random", let page = previews.read(endpoint: address, query: query) {
      let first = try #require(page.items.first { $0.hasPoster })
      let asset = ArtworkRequest(
        url: endpoint.appending(path: first.artwork(width: 480)), pixels: 720)
      #expect(ArtworkStore.shared.cached(asset) != nil)
    }
    guard let path = env["MYMEDIA_UI_OUTPUT"] else { return }
    try await captureArtwork(client: client, items: items, path: path)
  }

  @MainActor private func captureArtwork(client: PlaybackClient, items: [Clip], path: String)
    async throws
  {
    if let url = items.first?.backdrop(client) {
      _ = try? await ArtworkStore.shared.load(ArtworkRequest(url: url, pixels: 1920))
    }
    for item in items.prefix(3) {
      if let url = item.detailImage(item.detail("still"), client: client) {
        _ = try? await ArtworkStore.shared.load(ArtworkRequest(url: url, pixels: 640))
      }
    }
    for scheme in [ColorScheme.light, .dark] {
      let store = ShelfStore(client: client)
      let screen = NavigationStack {
        ScrollView {
          VStack(alignment: .leading, spacing: 22) {
            FeatureBanner(store: store, items: Array(items.prefix(4)))
            VStack(alignment: .leading, spacing: 12) {
              MediaHeading("继续观看")
              HStack(spacing: 16) {
                ForEach(items.prefix(3), id: \.id) { item in
                  HomeTile(item: item, client: client, resume: true)
                }
              }
            }.padding(.horizontal, Cinema.inset)
          }
        }.background(Cinema.surface(scheme))
      }.environment(\.colorScheme, scheme)
      try await render(screen, snapshot: path + "/\(scheme).png")
    }
  }
#endif

@Test @MainActor func captionRateInputPreservesPrecisionAndRejectsInvalidDrafts() {
  #expect(CaptionRateField.parse("1,042") == 1.042)
  #expect(CaptionRateField.parse("0.95998") == 0.96)
  #expect(CaptionRateField.parse("3") == 2)
  #expect(CaptionRateField.parse("0.1") == 0.5)
  #expect(CaptionRateField.parse("") == nil)
  #expect(CaptionRateField.parse("nan") == nil)
}

#if os(macOS)
  @Test @MainActor func returnControlAcceptsFirstClickAcrossItsLabel() throws {
    var presses = 0
    let host = NSHostingView(
      rootView: MediaReturnButton { presses += 1 }.frame(width: 84, height: 40))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 84, height: 40),
      styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    let control = try #require(host.hitTest(NSPoint(x: 42, y: 20)) as? MediaReturnButton.Control)
    #expect(control.acceptsFirstMouse(for: nil))
    #expect(!control.mouseDownCanMoveWindow)
    #expect(host.hitTest(NSPoint(x: 18, y: 20)) === control)
    #expect(host.hitTest(NSPoint(x: 65, y: 20)) === control)
    control.performClick(nil)
    #expect(presses == 1)
  }
#endif

@Test func measureCastAndPosterPreparation() async throws {
  let names = (1...40).map { "演员\($0)" }
  let characters = (1...40).map { "角色\($0) (voice)" }
  let rows = names.indices.map { index in
    [
      "id": String(index + 1), "role": "actors", "name": names[index],
      "character": characters[index],
    ]
  }
  let data = try JSONSerialization.data(withJSONObject: rows)
  let json = try #require(String(data: data, encoding: .utf8))
  var clip = Clip()
  clip.provider = "tmdb"
  clip.fields = [
    .with {
      $0.key = "actors"
      $0.value = names.joined(separator: "、")
    },
    .with {
      $0.key = "characters"
      $0.value = characters.joined(separator: "、")
    },
    .with {
      $0.key = "_credits"
      $0.value = json
    },
  ]
  let clips = (1...500).map { index in
    Clip.with {
      $0.id = String(index)
      $0.title = "星河物语 第\(index)集"
    }
  }
  let cache = PosterIndexCache()
  for _ in 0..<3 {
    let start = ContinuousClock.now
    let credits = CreditIndex(clip)
    let roles = credits.cast.map(credits.castRole)
    let middle = ContinuousClock.now
    let index = await cache.index(for: clips.map(PosterIndex.Title.init))
    let end = ContinuousClock.now
    print("Preparation cast=\(start.duration(to: middle)) index=\(middle.duration(to: end))")
    #expect(roles.count == 40)
    #expect(roles.last == "配音 · 角色40")
    #expect(index.ids == clips.map(\.id))
  }
}

@Test @MainActor func libraryDirectorySharesAutomaticReadsAndHonorsManualRefresh() async throws {
  var calls = 0
  let start = ContinuousClock.now
  let clock = { start }
  let directory = LibraryDirectory(now: clock) {
    calls += 1
    try await Task.sleep(for: .milliseconds(30))
    return LibraryDirectory.Snapshot(
      libraries: [.with { $0.id = "empty" }, .with { $0.id = "visible" }],
      counts: LibraryCounts(libraries: [.init(id: "empty", files: 0, works: nil)]))
  }
  async let home = directory.load()
  async let sidebar = directory.load()
  let (first, second) = try await (home, sidebar)
  #expect(first.visible.map(\.id) == ["visible"])
  #expect(second.visible == first.visible)
  #expect(calls == 1)
  _ = try await directory.load(reuseRecent: true)
  #expect(calls == 1)
  _ = try await directory.load()
  #expect(calls == 2)
}

@Test func renamedTitlesInvalidateThePosterIndex() async {
  let cache = PosterIndexCache()
  var clip = Clip()
  clip.id = "1"
  clip.title = "Alpha"
  let first = await cache.index(for: [.init(clip)])
  clip.title = "Beta"
  let second = await cache.index(for: [.init(clip)])
  #expect(first.keys == ["A"])
  #expect(second.keys == ["B"])
}

#if os(macOS)
  @Test @MainActor func centeredViewingSettingsRows() async throws {
    let output = ProcessInfo.processInfo.environment["MYMEDIA_UI_OUTPUT"]
    try await render(
      Form {
        Section("观看进度") {
          SettingAmount("续播回退", .constant(0), 0...120, "秒", [0, 5, 10])
          Toggle("自动播放下一集", isOn: .constant(true))
          SettingAmount("标记为已看", .constant(90), 50...100, "%", [75, 90, 95])
        }
      }.formStyle(.grouped).frame(width: 550, height: 200).environment(\.colorScheme, .light),
      snapshot: output.map { $0 + "/viewing-settings.png" })
  }
#endif

@Test @MainActor func prefetchPreservesNewerForegroundResults() async throws {
  let cache = CatalogPreviewStore()
  let query = CatalogQuery.desktopLibrary("a", kind: "anime", rules: CatalogRules())
  var fresh = Mymedia_V1_CatalogResponse()
  fresh.items = [.with { $0.id = "fresh" }]
  var old = fresh
  old.items[0].id = "old"
  await cache.warm(endpoint: "server", query: query) {
    cache.save(fresh, endpoint: "server", query: query)
    return old
  }
  await cache.warm(endpoint: "server", query: query) {
    Issue.record("Already cached")
    return old
  }
  #expect(cache.read(endpoint: "server", query: query)?.items == fresh.items)
  await cache.warm(endpoint: "other", query: query) { old }
  #expect(cache.read(endpoint: "other", query: query)?.items == old.items)
}

@Test func nearbyEpisodeImagesFavorTheSelectedEpisodeAndSameSeason() {
  let client = PlaybackClient(address: "http://127.0.0.1:1")
  let rows: [Clip] = (1...5).map { number in
    var row = Clip()
    row.id = String(number)
    row.season = number == 5 ? "2" : "1"
    row.fields = [
      .with {
        $0.key = "still"
        $0.value = "https://image.tmdb.org/t/p/w500/\(number).jpg"
      }
    ]
    return row
  }
  let urls = EpisodeSection.nearbyStills(rows, current: rows[2], client: client)
  #expect(urls.map(\.lastPathComponent) == ["3.jpg", "2.jpg", "4.jpg", "1.jpg"])
  #expect(urls.allSatisfy { $0.host == "127.0.0.1" && $0.path.hasPrefix("/images/tmdb/w500/") })
  #expect(EpisodeSection.nearbyStills(rows, current: Clip(), client: client).isEmpty)
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_EPISODE_IMAGE_CHECK"] == "1"))
@MainActor func featuredEpisodeImageReuse() async throws {
  let env = ProcessInfo.processInfo.environment
  let client = PlaybackClient(address: try #require(env["MYMEDIA_PROBE_URL"]))
  let item = try #require(env["MYMEDIA_PROBE_ITEM"])
  let clip = try #require(try await client.clips([item]).first)
  let start = ContinuousClock.now
  await RecentEpisodes.shared.prepareFeatured(clip, client: client)
  let warm = ContinuousClock.now
  let rows = RecentEpisodes.shared.read(client, library: clip.libraryID, clip: clip)
  let urls = EpisodeSection.nearbyStills(rows, current: clip, client: client)
  try #require(urls.count >= 2)
  for url in urls.prefix(2) {
    let request = ArtworkRequest(url: url, pixels: 640)
    let cached = try #require(ArtworkStore.shared.cached(request))
    let image = try await ArtworkStore.shared.load(request)
    #expect(cached === image)
  }
  print(
    "Episode artwork", rows.count, "preparation", start.duration(to: warm),
    "reuse", warm.duration(to: .now))
}

@Test @MainActor func rapidLibraryVisitsReuseFreshPaginationUntilInvalidated() async {
  let store = CatalogPreviewStore()
  let query = CatalogQuery.desktopLibrary("one", kind: "movie", rules: CatalogRules())
  var page = Mymedia_V1_CatalogResponse()
  page.items = [.with { $0.id = "film" }]
  page.next = "next"
  await store.warm(endpoint: "server", query: query) { page }
  #expect(store.favorite(endpoint: "server", item: "film", since: nil) == false)
  #expect(store.favorite(endpoint: "server", item: "film", since: .now) == nil)
  #expect(store.freshPage(endpoint: "other", query: query) == nil)
  #expect(store.freshPage(endpoint: "server", query: query)?.next == "next")
  #expect(store.freshPage(endpoint: "server", query: query)?.next == "next")
  store.invalidate("other")
  #expect(store.freshPage(endpoint: "server", query: query) != nil)
  store.invalidate("server")
  #expect(store.freshPage(endpoint: "server", query: query) == nil)
  await store.warm(endpoint: "other", query: query) { page }
  #expect(store.freshPage(endpoint: "other", query: query, now: .now + .seconds(16)) == nil)
  #expect(store.read(endpoint: "other", query: query)?.next == "")
}

private actor ReadCounter {
  var count = 0
  func send(_ url: URL) async throws -> Data {
    count += 1
    try await Task.sleep(for: .milliseconds(50))
    return Data(url.absoluteString.utf8)
  }
}

@Test func artworkBytesShareDownloadsAcrossSizesAndTint() async throws {
  let counter = ReadCounter()
  let store = ArtworkBytes { try await counter.send($0) }
  let url = URL(filePath: "/poster")
  async let small = store.load(url)
  async let large = store.load(url)
  let (a, b) = try await (small, large)
  #expect(a == b)
  let tint = try await store.load(url) { _ in
    Issue.record("The offline mirror should reuse the downloaded bytes")
    return Data()
  }
  #expect(tint == a)
  #expect(await counter.count == 1)
}

@Test func pendingReadsSeparateBodiesAndReleaseAfterCompletion() async throws {
  let counter = ReadCounter()
  let url = URL(filePath: "/Catalog")
  let store = PendingReads { _ in
    let data = try await counter.send(url)
    return (
      data, URLResponse(url: url, mimeType: nil, expectedContentLength: 0, textEncodingName: nil)
    )
  }
  func request(_ id: UInt8) -> URLRequest {
    var req = URLRequest(url: url)
    req.httpMethod = "POST"
    req.httpBody = Data([id])
    return req
  }
  let one = request(1)
  let two = request(2)
  async let a = store.data(for: one)
  async let b = store.data(for: one)
  async let c = store.data(for: two)
  _ = try await (a, b, c)
  #expect(await counter.count == 2)
  _ = try await store.data(for: one)
  #expect(await counter.count == 3)
}

@Test func moviesWithSeriesNamesSkipEpisodeQueries() async throws {
  var movie = Clip()
  movie.libraryKind = "movie"
  movie.series = "Movie"
  movie.id = UUID().uuidString
  let client = PlaybackClient(address: "http://127.0.0.1:1")
  let skips = try await client.episodeSkips(movie, duration: 60)
  #expect(skips == nil)
  let result = try await EpisodeSection.load(library: "a", clip: movie) { _ in
    Issue.record("Unexpected episode lookup")
    return .init()
  }
  #expect(result.rows.isEmpty)
  movie.libraryKind = "series"
  #expect(movie.supportsEpisodes)
}

@Test func onlyContentAddressedAndVersionedArtworkOutlivesTheRefreshInterval() throws {
  func versioned(_ path: String) throws -> Bool {
    let url = try #require(URL(string: "https://example.test/images/" + path))
    return ArtworkRequest(url: url, pixels: 720).isVersioned
  }
  let digest = String(repeating: "d", count: 64)
  #expect(try versioned("catalog/v2-\(UUID())-\(UUID()).webp"))
  #expect(try versioned("posters/\(digest)-480-q82-v1.webp"))
  #expect(try versioned("posters/\(digest)-1440-q90-v1.webp"))
  #expect(try !versioned("catalog/v2-cover.webp"))
  #expect(try !versioned("posters/cover.webp"))
  #expect(try !versioned("cover/\(UUID())"))
}
