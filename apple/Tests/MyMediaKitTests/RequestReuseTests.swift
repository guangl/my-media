import Foundation
import MediaArtworkCore
import MyMediaAPI
import Testing

@testable import MyMediaKit
@testable import MyMediaTransport
@testable import MyMediaUI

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
  let store = ArtworkCache { try await counter.send($0) }
  let url = URL(filePath: "/poster")
  async let small = store.load(url)
  async let large = store.load(url)
  let (firstImage, secondImage) = try await (small, large)
  #expect(firstImage == secondImage)
  let tint = try await store.load(url) { _ in
    Issue.record("The offline mirror should reuse the downloaded bytes")
    return Data()
  }
  #expect(tint == firstImage)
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
  async let first = store.data(for: one)
  async let duplicate = store.data(for: one)
  async let other = store.data(for: two)
  _ = try await (first, duplicate, other)
  #expect(await counter.count == 2)
  _ = try await store.data(for: one)
  #expect(await counter.count == 3)
}

@Test func episodeNumberAloneSupportsSkipsWithoutSeriesLookup() {
  var clip = Clip()
  clip.episode = "2"
  #expect(clip.supportsEpisodeSkips)
  #expect(!clip.supportsEpisodes)
  clip.libraryKind = "series"
  #expect(clip.supportsEpisodeSkips)
  clip.libraryKind = "movie"
  #expect(!clip.supportsEpisodeSkips)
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

@Test func transportPreservesServerPrefixAndSeparatesStreamHeaders() throws {
  let transport = try ConnectTransport("https://nas.local:8443/media///")
  let unary = try transport.request("example.Service/Read", timeout: 41)
  #expect(unary.url?.absoluteString == "https://nas.local:8443/media/example.Service/Read")
  #expect(unary.httpMethod == "POST")
  #expect(unary.timeoutInterval == 41)
  #expect(unary.value(forHTTPHeaderField: "Connect-Protocol-Version") == "1")
  #expect(unary.value(forHTTPHeaderField: "Content-Type") == "application/proto")
  let stream = try transport.request("example.Service/Watch", streaming: true)
  #expect(stream.value(forHTTPHeaderField: "Content-Type") == "application/connect+proto")
  #expect(stream.timeoutInterval == 3600)
}

@Test func mirrorRechecksSizeWhenReusingAnArtworkDownload() async throws {
  let base = URL(filePath: "/mirror-test/" + UUID().uuidString)
  let small = base.appending(path: "poster")
  let large = base.appending(path: "oversized")
  let bytes = Data([1, 2, 3])
  _ = try await ArtworkBytes.shared.load(small) { _ in bytes }
  #expect(try await MirrorArtwork.fetch(small) == bytes)
  _ = try await ArtworkBytes.shared.load(large) { _ in Data(count: (8 << 20) + 1) }
  do {
    _ = try await MirrorArtwork.fetch(large)
    Issue.record("Oversized artwork must not enter the offline mirror")
  } catch let error as URLError {
    #expect(error.code == .dataLengthExceedsMaximum)
  }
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
