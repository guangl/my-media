import Darwin
import Foundation
import MyMediaTransport
import Testing

@testable import MediaPlayerCore
@testable import MyMediaKit

#if os(macOS)
  import AVFoundation
  import SwiftUI
#endif

@Test func forwardBufferTargetsFiveMinutesWithinServerBudget() {
  var policy = BufferPolicy(limitMiB: 384, speed: 1, bitrate: 7_822_270, throughput: 0)
  #expect(policy.forwardSeconds == 300)
  policy.throughput = 6_000_000
  #expect(policy.forwardSeconds == 300)
  policy.speed = 0.5
  #expect(policy.forwardSeconds == 150)
  policy.speed = 2
  #expect(policy.forwardSeconds == Double(307 * 8_388_608) / policy.bitrate)
  policy.bitrate = 0
  #expect(policy.forwardSeconds == 36)
}

@Test func adaptiveBuffer() {
  var policy = BufferPolicy(limitMiB: 32, speed: 2, bitrate: 40_000_000, throughput: 12_000_000)
  #expect(policy.forwardSeconds < 6)
  #expect(!policy.canPreload(remaining: 25, buffer: 3))
  policy.throughput = 200_000_000
  #expect(policy.canPreload(remaining: 5, buffer: 5))
}

@Test @MainActor func offlineSnapshots() throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let journal = ProgressJournal(storage: storage)
  var req = WatchRequest()
  req.session = "local"
  req.sequence = 1
  journal.record(req, for: "a")
  req.sequence = 2
  journal.record(req, for: "a")
  let restarted = ProgressJournal(storage: storage)
  #expect(restarted.pending("b").isEmpty)
  let bytes = try #require(restarted.pending("a")["local"])
  #expect(try WatchRequest(serializedBytes: bytes).sequence == 2)
}

#if os(macOS)
  @Test @MainActor func livePlayback() async throws {
    let env = ProcessInfo.processInfo.environment
    guard let address = env["MYMEDIA_PLAYBACK_URL"], let id = env["MYMEDIA_ITEM"] else { return }
    let client = PlaybackClient(address: address)
    let info = try await client.start(id, engine: "apple")
    let url = try client.mediaURL(info)
    let generator = AVAssetImageGenerator(asset: AVURLAsset(url: url))
    let frame = try await generator.image(at: .zero).image
    #expect(frame.width > 0)
    var sample = WatchRequest()
    sample.session = info.session
    sample.action = "progress"
    sample.position = 6
    sample.sequence = 1
    let journal = ProgressJournal.shared
    journal.record(sample, for: address)
    await journal.flush(client)
    #expect(journal.pending(address).isEmpty)
    let next = try await client.start(id, engine: "apple")
    #expect(next.position == 6)
    await client.close(info.session)
    await client.close(next.session)
    for case let item? in [env["MYMEDIA_ITEM"], env["MYMEDIA_ALT"], env["MYMEDIA_CUT"]] {
      try await nativePlayback(client, item)
    }
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BUFFER_ITEM"] != nil))
  @MainActor func livePlaybackDirectBufferCoversFiveMinutesAndSeeks() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let model = PlayerModel.review(client, at: 0)
    defer { model.close() }
    model.native.isMuted = true
    var clip = Clip()
    clip.id = try #require(env["MYMEDIA_BUFFER_ITEM"])
    await model.open(clip, fromStart: true)
    model.pause(false)
    let item = try #require(model.native.currentItem)
    let output = AVPlayerItemVideoOutput(pixelBufferAttributes: .init())
    item.add(output)
    var decoded = false
    for _ in 0..<100 {
      try await Task.sleep(for: .milliseconds(200))
      model.tick()
      if output.pixelBufferAndDisplayTime(forItemTime: item.currentTime()).pixelBuffer != nil {
        decoded = true
      }
      if model.buffer >= 300 && model.current > 1 && decoded { break }
      if model.directBuffer == nil { break }
    }
    print(
      "Direct buffer", model.buffer, model.directBuffer?.ahead ?? 0, model.current,
      item.error?.localizedDescription ?? model.error)
    try #require(model.directBuffer != nil && decoded && model.current > 1 && model.buffer >= 300)
    let session = try #require(model.info)
    let history = SeekCache<Int>(capacity: 4 << 20)
    let small = DirectBuffer(
      origin: try client.mediaURL(session), duration: session.duration, capacity: 2 << 20,
      mode: "memory", history: history)
    defer { small.stop() }
    let first = try await small.fetch(0)
    _ = try await small.fetch(1 << 20)
    // Block 1 is evicted from this two-block window by the next read.
    _ = try await small.fetch(2 << 20)
    await history.flush()
    let saved = try #require(history.read(1 << 20))
    #expect(first.count == 1 << 20)
    #expect(try await small.fetch(1 << 20) == saved)
    for target in [330.0, 7.0] {
      model.seek(target)
      for _ in 0..<50 {
        try await Task.sleep(for: .milliseconds(100))
        model.tick()
        if abs(item.currentTime().seconds - target) < 0.5 { break }
      }
      #expect(abs(item.currentTime().seconds - target) < 0.5)
    }
  }

  @MainActor private func nativePlayback(_ client: PlaybackClient, _ id: String) async throws {
    let info = try await client.start(id, engine: "apple")
    let item = AVPlayerItem(url: try client.mediaURL(info))
    let player = AVPlayer(playerItem: item)
    player.isMuted = true
    player.play()
    for _ in 0..<200 {
      if item.status == .failed || player.currentTime().seconds > 0.1 { break }
      try await Task.sleep(for: .milliseconds(40))
    }
    print(
      "AVPlayer", info.mode, player.currentTime().seconds, item.error?.localizedDescription ?? "")
    try #require(player.currentTime().seconds > 0.1)
    player.pause()
    for value in [9, 2, 6] {
      let target = CMTime(seconds: Double(value), preferredTimescale: 600)
      let moved = await player.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
      #expect(moved && abs(player.currentTime().seconds - Double(value)) < 0.15)
    }
    player.replaceCurrentItem(with: nil)
    await client.close(info.session)
  }
#endif

@Test @MainActor func playbackStallUsesElapsedTimeAcrossClockChanges() {
  let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  model.info = SessionInfo()
  model.paused = false
  let start = ContinuousClock.now
  model.tick(now: start + .seconds(1))
  #expect(!model.waiting)
  model.tick(now: start + .seconds(2))
  #expect(model.waiting)
  model.paused = true
  model.tick(now: start + .milliseconds(2100))
  #expect(model.waiting)
  model.tick(now: start + .milliseconds(2200))
  #expect(!model.waiting)
}

@Test @MainActor func offlineClockSurvivesSkewAndRestart() throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let clock = ViewingClock(storage: storage)
  let start = ContinuousClock.now
  let end = start + .milliseconds(200)
  clock.calibrate("a", server: 1000, start: start, end: end, wall: 4600)
  clock.calibrate("b", server: 1000, start: start, end: start, wall: 100)
  clock.calibrate("a", server: 9000, start: start, end: start + .seconds(3), wall: 5000)
  #expect(abs(clock.now("a", instant: end + .seconds(8), wall: 100) - 1008.1) < 0.001)
  let restarted = ViewingClock(storage: storage)
  #expect(abs(restarted.now("a", wall: 4610) - 1010.1) < 0.001)
  #expect(restarted.now("b", wall: 110) == 1010)
  #expect(restarted.now("c", wall: 110) == 110)
}

@Test @MainActor func concurrentProgressFlushRetriesLatestSnapshot() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let journal = ProgressJournal(storage: storage)
  var request = WatchRequest()
  request.session = "episode"
  request.sequence = 1
  journal.record(request, for: "nas")
  var sending = false
  var joined = false
  var delivered: [UInt32] = []
  let first = Task {
    await journal.replay("nas") { sample in
      #expect(sample.sequence == 1)
      sending = true
      while !joined { await Task.yield() }
      sending = false
      throw URLError(.networkConnectionLost)
    }
  }
  for _ in 0..<1000 where !sending { await Task.yield() }
  #expect(sending)
  request.sequence = 2
  journal.record(request, for: "nas")
  joined = true
  await journal.replay("nas") { sample in
    #expect(!sending)
    delivered.append(sample.sequence)
  }
  #expect(delivered == [2])
  await first.value
  #expect(ProgressJournal(storage: storage).pending("nas").isEmpty)
}

@Test @MainActor func rejectedProgressKeepsHistoryAndAllowsOtherSessions() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let journal = ProgressJournal(storage: storage)
  var request = WatchRequest()
  request.sequence = 1
  for session in ["wrong", "good", "updated"] {
    request.session = session
    journal.record(request, for: "nas")
  }
  var accepted = Set<String>()
  await journal.replay("nas") { sample in
    if sample.session == "updated" && sample.sequence == 1 {
      var next = sample
      next.sequence = 2
      journal.record(next, for: "nas")
    } else if sample.session != "wrong" {
      accepted.insert(sample.session)
      return
    }
    throw ConnectError(code: .invalidArgument, message: "invalid")
  }
  #expect(accepted == ["updated", "good"])
  #expect(journal.rejected["nas"] == ["wrong"])
  await journal.replay("nas") { _ in Issue.record("should wait for retry") }
  let restarted = ProgressJournal(storage: storage)
  #expect(Array(restarted.pending("nas").keys) == ["wrong"])
  await restarted.replay("nas") { _ in }
  #expect(restarted.pending("nas").isEmpty)
}

#if os(macOS)
  @Test @MainActor func offlineProgressReconnectsAtSameAddress() async throws {
    let name = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: name))
    defer { storage.removePersistentDomain(forName: name) }
    // Reserve a loopback endpoint without accepting connections until after restart.
    let listener = socket(AF_INET, SOCK_STREAM, 0)
    try #require(listener >= 0)
    defer { close(listener) }
    var address = sockaddr_in()
    address.sin_family = sa_family_t(AF_INET)
    address.sin_addr.s_addr = inet_addr("127.0.0.1")
    var size = socklen_t(MemoryLayout<sockaddr_in>.size)
    let reserved = withUnsafeMutablePointer(to: &address) {
      $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        bind(listener, $0, size) == 0 && getsockname(listener, $0, &size) == 0
      }
    }
    try #require(reserved)
    let client = PlaybackClient(address: "http://127.0.0.1:\(UInt16(bigEndian: address.sin_port))")
    let journal = ProgressJournal(storage: storage)
    var request = WatchRequest()
    request.session = UUID().uuidString
    request.action = "progress"
    request.sequence = 1
    journal.record(request, for: client.address)
    await journal.flush(client)
    let restarted = ProgressJournal(storage: storage)
    try #require(restarted.pending(client.address)[request.session] != nil)
    try #require(listen(listener, 1) == 0)
    let expected = try request.serializedData()
    let responder = Task.detached { acknowledgeProgress(listener, expected) }
    await restarted.flush(client)
    #expect(await responder.value)
    #expect(restarted.pending(client.address).isEmpty)
  }

  private func acknowledgeProgress(_ listener: Int32, _ expected: Data) -> Bool {
    var event = pollfd(fd: listener, events: Int16(POLLIN), revents: 0)
    guard poll(&event, 1, 6000) > 0 else { return false }
    let socket = accept(listener, nil, nil)
    guard socket >= 0 else { return false }
    defer { close(socket) }
    var timeout = timeval(tv_sec: 3, tv_usec: 0)
    setsockopt(socket, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
    var bytes = [UInt8](repeating: 0, count: 4096)
    var received = Data()
    while received.range(of: expected) == nil {
      let count = recv(socket, &bytes, bytes.count, 0)
      guard count > 0, received.count < 16384 else { return false }
      received.append(contentsOf: bytes.prefix(count))
    }
    guard received.range(of: Data("WatchState".utf8)) != nil else { return false }
    let reply =
      "HTTP/1.1 200 OK\r\nContent-Type: application/proto\r\n"
      + "Content-Length: 2\r\nConnection: close\r\n\r\n\u{18}\u{01}"
    return send(socket, reply, reply.utf8.count, 0) == reply.utf8.count
  }
#endif

@Test func repeatedSeekCompletionCannotMaskStalledPlayback() {
  var retries = PlaybackRetries()
  for _ in 0..<4 {
    let allowed = retries.begin()
    #expect(allowed)
    retries.observe(131)
    retries.observe(131.02)
  }
  let exhausted = retries.begin()
  #expect(!exhausted)
  retries.observe(131.3)
  for _ in 0..<4 {
    let allowed = retries.begin()
    #expect(allowed)
  }
}

@Test @MainActor func downloadRefreshSkipsMarksPlaybackAndPartialCopiesAcrossPages() async throws {
  let name = UUID().uuidString
  let root = FileManager.default.temporaryDirectory.appending(path: name)
  let defaults = try #require(UserDefaults(suiteName: name))
  defer {
    defaults.removePersistentDomain(forName: name)
    try? FileManager.default.removeItem(at: root)
  }
  let marks = OfflineMarks(storage: defaults)
  let store = try DownloadStore(directory: root)
  let address = "file:///offline"
  var copies = [OfflineCopy]()
  for index in 0..<52 {
    var clip = Clip()
    clip.id = String(format: "%03d", index)
    clip.title = clip.id
    clip.path = clip.id + ".mp4"
    let row = try store.entry(address, clip: clip)
    row.size = 1
    row.received = index == 2 ? 0 : 1
    row.duration = 6000
    row.position = 4800
    copies.append(row)
  }
  marks.record(address, item: copies[0].item, watched: true)
  store.playing[copies[1].key] = 1
  store.persist()
  var pages = [Int]()
  try await store.refreshPositions(address, marks: marks) { ids in
    pages.append(ids.count)
    return ids.map { id in
      var clip = Clip()
      clip.id = id
      if id != "003" { clip.progress.position = 3600 }
      return clip
    }
  }
  #expect(pages == [47, 2])
  #expect(copies.prefix(4).allSatisfy { $0.position == 4800 })
  #expect(copies.dropFirst(4).allSatisfy { $0.position == 3600 })
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_CUT"] != nil))
@MainActor func livePlaybackUsesServerAudioTimeline() async throws {
  let env = ProcessInfo.processInfo.environment
  let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
  let model = PlayerModel.review(client, at: 2)
  defer { model.close() }
  var clip = Clip()
  clip.id = try #require(env["MYMEDIA_CUT"])
  await model.open(clip, preload: true)
  try #require(model.info?.mode == "audio")
  model.native.isMuted = true
  #expect(model.native.currentItem?.asset is AVURLAsset)
  model.pause(false)
  for _ in 0..<150 {
    model.tick()
    if model.native.currentTime().seconds > 2.25 { break }
    try await Task.sleep(for: .milliseconds(30))
  }
  #expect(model.native.currentTime().seconds > 2.25 && model.error.isEmpty)
}
