import Foundation
import MediaArtworkCore
import MediaTransferCore
import Testing

@Test func validatesPartialResponsesAtIntegerBoundary() throws {
  let url = try #require(URL(string: "https://example.invalid/video"))
  let size = Int64.max
  let start = size - 2
  let requests = MediaTransfer.ranges(
    url: url, tag: "v1", remaining: (start, size), block: 4096, limit: 2)
  #expect(requests.count == 1)
  #expect(requests.first?.value(forHTTPHeaderField: "Range") == "bytes=\(start)-\(size - 1)")
  let reply = try #require(
    HTTPURLResponse(
      url: url, statusCode: 206, httpVersion: nil,
      headerFields: ["ETag": "v1", "Content-Range": "bytes \(start)-\(size - 1)/\(size)"]))
  let end = try MediaTransfer.validatedEnd(
    response: reply, tag: "v1", remaining: (0, size), start: start, count: 2)
  #expect(end == size)
  for (tag, count) in [("v2", 2), ("v1", 3), ("v1", 1), ("v1", 0)] {
    #expect(throws: URLError.self) {
      try MediaTransfer.validatedEnd(
        response: reply, tag: tag, remaining: (0, size), start: start, count: count)
    }
  }
}

@Test func separateArtworkCachesDoNotShareOriginals() async throws {
  let key = URL(fileURLWithPath: "/poster")
  let one = ArtworkCache(immutable: { _ in true }, fetch: { _ in Data([1]) })
  let two = ArtworkCache { _ in Data([2]) }
  let first = try await one.load(key)
  let reused = try await one.load(key) { _ in throw URLError(.badURL) }
  let other = try await two.load(key)
  #expect(first == reused)
  #expect(other != first)
}
