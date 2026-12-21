import Foundation
import Testing

@testable import MyMediaKit

@Test func hlsWindowOnlyCountsContinuousSegmentsAndReleasesOldData() throws {
  let playlist = Data("#EXTM3U\n#EXTINF:4.0,\n0.ts\n#EXTINF:6,\n1.ts\n#EXTINF:7,\n2.ts\n".utf8)
  var window = try HLSWindow(playlist: playlist, capacity: 2)
  window.insert(Data([1]), for: "0.ts")
  window.insert(Data([3]), for: "2.ts")
  window.insert(Data([2]), for: "1.ts")
  #expect(window.advance(to: 2, target: 300).seconds == 2)
  #expect(window.advance(to: 5, target: 300).next == "1.ts")
  #expect(window.bytes == 1)
  window.insert(Data([2]), for: "1.ts")
  #expect(window.advance(to: 5, target: 300).seconds == 12)
  #expect(window.advance(to: 0, target: 2).seconds == 0)
  #expect(window.bytes == 0)
}

@Test @MainActor func hlsBufferServesOnlyLocalPlaylist() async throws {
  let playlist = Data("#EXTM3U\n#EXTINF:4.0,\n0.m4s\n".utf8)
  let origin = try #require(URL(string: "http://127.0.0.1:1/index.m3u8"))
  let cache = try HLSBuffer(origin: origin, capacity: 1000, playlist: playlist)
  defer { cache.stop() }
  try await cache.start()
  let url = try #require(cache.url)
  #expect(url.host == "127.0.0.1")
  let (data, _) = try await URLSession.shared.data(from: url)
  #expect(data == playlist)
}

@Test @MainActor func hlsPrefetchReusesSegmentsAndStopsAtBudget() async throws {
  let playlist = Data("#EXTM3U\n#EXTINF:5,\n0.ts\n#EXTINF:5,\n1.ts\n#EXTINF:5,\n2.ts\n".utf8)
  let origin = try #require(URL(string: "http://127.0.0.1:1/index.m3u8"))
  var downloads = [String]()
  let cache = try HLSBuffer(origin: origin, capacity: 2, playlist: playlist) { url in
    downloads.append(url.lastPathComponent)
    return Data([42])
  }
  defer { cache.stop() }
  try await cache.start()
  let local = try #require(cache.url).deletingLastPathComponent()
  #expect(cache.update(time: 0, seconds: 300, playing: false) == 0)
  #expect(downloads.isEmpty)
  _ = cache.update(time: 0, seconds: 300, playing: true)
  await cache.prefetch?.value
  #expect(cache.update(time: 0, seconds: 300, playing: false) == 10)
  let (data, _) = try await URLSession.shared.data(from: local.appendingPathComponent("1.ts"))
  #expect(data == Data([42]))
  #expect(downloads == ["0.ts", "1.ts", "2.ts"])
  _ = cache.update(time: 6, seconds: 300, playing: true)
  await cache.prefetch?.value
  #expect(cache.update(time: 6, seconds: 300, playing: false) == 9)
}

@Test @MainActor func cachedSegmentsSurviveAnUpstreamDisconnect() async throws {
  let playlist = Data("#EXTM3U\n#EXTINF:6,\n0.m4s\n#EXTINF:6,\n1.m4s\n".utf8)
  let origin = try #require(URL(string: "http://127.0.0.1:1/index.m3u8"))
  let upstream = try HLSBuffer(origin: origin, capacity: 128, playlist: playlist) { url in
    Data(url.lastPathComponent.utf8)
  }
  defer { upstream.stop() }
  try await upstream.start()
  let source = try #require(upstream.url)
  let cache = try HLSBuffer(origin: source, capacity: 128, playlist: playlist)
  defer { cache.stop() }
  try await cache.start()
  let local = try #require(cache.url).deletingLastPathComponent()
  _ = cache.update(time: 0, seconds: 300, playing: true)
  await cache.prefetch?.value
  cache.suspend()
  upstream.stop()
  #expect(cache.update(time: 2, seconds: 300, playing: false) == 10)
  for name in ["0.m4s", "1.m4s"] {
    let (data, _) = try await URLSession.shared.data(from: local.appendingPathComponent(name))
    #expect(data == Data(name.utf8))
  }
}

@Test func hlsWindowRejectsUnexpectedSegmentPaths() {
  for path in ["../0.ts", "1.ts", "https://example.org/0.ts"] {
    let playlist = Data("#EXTM3U\n#EXTINF:4,\n\(path)\n".utf8)
    #expect(throws: URLError.self) { try HLSWindow(playlist: playlist, capacity: 128) }
  }
}
