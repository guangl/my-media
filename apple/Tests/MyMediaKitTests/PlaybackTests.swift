import Connect
import Darwin
import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AVFoundation
  import SwiftUI
#endif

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
    let player = try #require(MPV(muted: true))
    let info = try await client.start(id, engine: "mpv")
    let url = try client.mediaURL(info)
    try await exercise(player, url, client, info, env["MYMEDIA_FRAME_PATH"])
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

  @MainActor private func exercise(
    _ player: MPV, _ url: URL, _ client: PlaybackClient, _ info: SessionInfo, _ output: String?
  ) async throws {
    let start = Date()
    try player.load(url, start: 0)
    var image: CGImage?
    var frames = 0
    for _ in 0..<300 {
      if let frame = player.frame() {
        image = frame
        frames += 1
      }
      if frames >= 3 && player.number("time-pos") > 0 { break }
      try await Task.sleep(for: .milliseconds(12))
    }
    print("mpv frames", frames, "startup", Date().timeIntervalSince(start))
    try #require(frames >= 3)
    player.set("pause", "yes")
    player.set("speed", "1.5")
    #expect(player.number("speed") == 1.5)
    for target in [9.0, 2.0, 6.0] {
      image = try await seek(player, to: target)
    }
    if let path = output {
      try await Task.sleep(for: .milliseconds(150))
      try capture(client, info, player.frame() ?? image, path)
    }
    player.step(1)
    for _ in 0..<100 {
      _ = player.frame()
      if player.number("time-pos") > 6.02 { break }
      try await Task.sleep(for: .milliseconds(15))
    }
    let stepped = player.number("time-pos")
    #expect(abs(stepped - 6 - 1 / 24.0) < 0.02, "Frame step ended at \(stepped)")
  }
  @MainActor private func seek(_ player: MPV, to target: Double) async throws -> CGImage {
    var image: CGImage?
    player.seek(target)
    // Wait for a rendered frame and a settled playhead before sending the next command.
    var stable = 0
    for _ in 0..<150 {
      // A paused seek can publish its only frame before the time-pos event.
      // Require both a post-command frame and five consecutive position samples.
      if let frame = player.frame() { image = frame }
      if abs(player.number("time-pos") - target) >= 0.02 {
        stable = 0
      } else if image != nil {
        stable += 1
        if stable >= 5 { break }
      }
      try await Task.sleep(for: .milliseconds(15))
    }
    try #require(stable >= 5, "Seek to \(target) stopped at \(player.number("time-pos"))")
    return try #require(image)
  }

  @MainActor private func capture(
    _ client: PlaybackClient, _ info: SessionInfo, _ frame: CGImage?, _ path: String
  ) throws {
    let model = PlayerModel(client: client)
    model.info = info
    model.engine = "mpv"
    model.image = frame
    model.current = 6
    model.speed = 1.5
    var clip = Clip()
    clip.title = "Orbit"
    let view = PlayerScreen(
      client: client, clip: clip, episodes: [clip], mode: "auto", model: model
    ).frame(width: 960, height: 680).environment(\.colorScheme, .dark)
    let host = NSHostingView(rootView: view)
    host.frame = NSRect(x: 0, y: 0, width: 960, height: 680)
    host.appearance = NSAppearance(named: .darkAqua)
    host.layoutSubtreeIfNeeded()
    let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: rep)
    let bytes = try #require(rep.representation(using: .png, properties: [:]))
    try bytes.write(to: URL(filePath: path))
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
