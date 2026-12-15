import Foundation
import Testing

@testable import MyMediaKit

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
  import SwiftUI
  import AVFoundation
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
