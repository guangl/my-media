import Foundation
import Testing

@testable import MyMediaKit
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
  let store = ArtworkBytes { try await counter.send($0) }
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
