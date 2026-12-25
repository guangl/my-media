import Foundation
import Testing

@testable import MediaPlayerCore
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

@Test @MainActor func failedPrefetchBacksOffButForegroundCanRetry() async throws {
  let playlist = Data("#EXTM3U\n#EXTINF:5,\n0.m4s\n".utf8)
  let origin = try #require(URL(string: "http://127.0.0.1:1/index.m3u8"))
  var requests = [String]()
  let cache = try HLSBuffer(origin: origin, capacity: 2, playlist: playlist) { url in
    requests.append(url.lastPathComponent)
    if requests.count == 1 { throw URLError(.networkConnectionLost) }
    return Data([1, 2, 3])
  }
  defer { cache.stop() }
  try await cache.start()
  let root = try #require(cache.url).deletingLastPathComponent()
  _ = cache.update(time: 0, seconds: 10, playing: true)
  await cache.prefetch?.value
  #expect(cache.update(time: 0, seconds: 10, playing: true) == 0)
  #expect(cache.prefetch == nil)
  var head = URLRequest(url: root.appendingPathComponent("init.mp4"))
  head.httpMethod = "HEAD"
  let (body, response) = try await URLSession.shared.data(for: head)
  #expect(body.isEmpty && response.expectedContentLength == 3)
  let (data, _) = try await URLSession.shared.data(from: root.appendingPathComponent("0.m4s"))
  #expect(data == Data([1, 2, 3]))
  #expect(requests == ["0.m4s", "init.mp4", "0.m4s"])
  #expect(cache.update(time: 0, seconds: 10, playing: false) == 0)
}

@Test @MainActor func playerHonorsBudgetAndStorageModeForLocalPlaylist() async throws {
  let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  let directory = folder.appending(path: "play/session")
  try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  defer { try? FileManager.default.removeItem(at: folder) }
  try Data("#EXTM3U\n#EXTINF:5,\n0.ts\n".utf8).write(to: directory.appending(path: "index.m3u8"))
  let player = PlayerModel(client: PlaybackClient(address: folder.absoluteString), downloads: nil)
  defer { player.stopHLSBuffer() }
  var session = SessionInfo()
  session.url = "/play/session/index.m3u8"
  session.playbackCacheMib = 1024
  for mode in ["memory", "hybrid", "disk"] {
    session.playbackCacheMode = mode
    player.applyCachePolicy(session, preload: true)
    player.hlsBuffer = await player.makeHLSBuffer(session, preload: true)
    let cache = try #require(player.hlsBuffer)
    #expect(cache.url?.host == "127.0.0.1")
    #expect(cache.capacity == 32 * 1_048_576 * 8 / 10)
    player.applyCachePolicy(session, preload: false)
    cache.promote(capacity: player.bufferCapacity)
    #expect(cache.capacity == 1024 * 1_048_576 * 8 / 10)
    #expect(player.nativeBufferSeconds <= 18 * player.actualSpeed)
    player.stopHLSBuffer()
    #expect(player.hlsBuffer == nil)
    let normal = try #require(await player.makeHLSBuffer(session))
    #expect(normal.capacity == cache.capacity)
    normal.stop()
  }
}

@Test @MainActor func seekHistoryBoundsDiskUseAndReleasesMappings() async throws {
  let cache = SeekCache<Int>(capacity: 8192)
  let block = Data(repeating: 1, count: 4096)
  cache.store(block, for: 0)
  cache.store(block, for: 1)
  #expect(cache.read(0) == block)
  cache.store(block, for: 2)
  cache.store(Data(count: 8193), for: 3)
  await cache.flush()
  #expect(cache.bytes == 8192)
  #expect(cache.read(0) == block)
  #expect(cache.read(1) == nil)
  #expect(cache.read(2) == block)
  cache.stop()
  #expect(cache.bytes == 0)
  #expect(cache.read(2) == nil)
  let policy = SeekCache<String>()
  policy.configure(mode: "memory", forwardCapacity: 32 << 20)
  #expect(policy.capacity == 0)
  policy.configure(mode: "memory", forwardCapacity: (1024 << 20) * 8 / 10)
  #expect(policy.capacity == 2 << 30)
}

@Test @MainActor func hlsRewindAfterWindowEvictionDoesNotRequestAnotherSegment() async throws {
  let playlist = Data("#EXTM3U\n#EXTINF:5,\n0.m4s\n#EXTINF:5,\n1.m4s\n".utf8)
  let origin = try #require(URL(string: "http://127.0.0.1:1/index.m3u8"))
  var requests = [String]()
  let cache = try HLSBuffer(origin: origin, capacity: 1024 << 20, playlist: playlist) { url in
    requests.append(url.lastPathComponent)
    return Data(repeating: url.lastPathComponent == "0.m4s" ? 0 : 1, count: 4096)
  }
  defer { cache.stop() }
  try await cache.start()
  let local = try #require(cache.url).deletingLastPathComponent()
  for time in [0.0, 5.0, 0.0] {
    _ = cache.update(time: time, seconds: 5, playing: true)
    await cache.prefetch?.value
    #expect(cache.update(time: time, seconds: 5, playing: false) == 5)
  }
  let (data, _) = try await URLSession.shared.data(from: local.appendingPathComponent("0.m4s"))
  #expect(data == Data(count: 4096))
  #expect(requests == ["0.m4s", "1.m4s"])
}
