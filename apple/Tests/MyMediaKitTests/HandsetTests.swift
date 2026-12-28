#if os(macOS)
  import AVFoundation
  import Foundation
  import MediaPlayerCore
  import Testing

  @testable import MyMediaKit

  // Stall recovery replaces the item. The old output can still report its frozen clock.
  @MainActor private final class FrameProbe {
    private(set) var item: AVPlayerItem?
    private(set) var output = AVPlayerItemVideoOutput(pixelBufferAttributes: .init())

    func follow(_ next: AVPlayerItem?) {
      guard next !== item else { return }
      item?.remove(output)
      item = next
      output = AVPlayerItemVideoOutput(pixelBufferAttributes: .init())
      next?.add(output)
    }
  }

  @Test @MainActor func frameProbeFollowsReloadedItem() {
    let first = AVPlayerItem(asset: AVMutableComposition())
    let second = AVPlayerItem(asset: AVMutableComposition())
    let probe = FrameProbe()
    probe.follow(first)
    let original = probe.output
    probe.follow(first)
    #expect(probe.output === original)
    probe.follow(second)
    #expect(first.outputs.isEmpty)
    #expect(second.outputs.first === probe.output)
    #expect(probe.output !== original)
    probe.follow(nil)
    #expect(second.outputs.isEmpty)
  }

  // Opt in only with a disposable fixture shared with the iPhone debug player.
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_HANDSET_TEST"] == "1"))
  @MainActor func resumeFromPhoneAndPauseOnMac() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PROBE_URL"]))
    var clip = Clip()
    clip.id = try #require(env["MYMEDIA_PROBE_ITEM"])
    let previous = try await client.records("history", item: clip.id)
    let phone = try #require(previous.records.first)
    #expect(phone.device == "iPhone")
    try #require(!phone.watched && phone.position > 0)
    let model = PlayerModel(client: client)
    defer { model.close() }
    await model.open(clip, preload: true)
    let info = try #require(model.info)
    #expect(abs(info.position - phone.position) < 0.01)
    model.native.isMuted = true
    model.setVolume(0)
    model.pause(false)
    // Allow for the resume lead-in and the initial network buffer.
    let deadline = ContinuousClock.now + .seconds(30)
    while model.current < phone.position + 1 && ContinuousClock.now < deadline {
      model.tick()
      try await Task.sleep(for: .milliseconds(25))
    }
    model.pause(true)
    try #require(model.current > phone.position + 0.8)
    for _ in 0..<50 {
      let reply = try await client.records("resume", item: clip.id)
      // The same session can still report its last periodic sample while pause is in flight.
      if let resume = reply.records.first, resume.session == info.session,
        abs(resume.position - model.current) < 0.1
      {
        print(
          "Phone pause", phone.position, "Mac resume", info.position, "Mac pause", resume.position)
        return
      }
      try await Task.sleep(for: .milliseconds(100))
    }
    Issue.record("Mac pause did not reach the server")
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_MAC_BUFFER_CHECK"] == "1"))
  @MainActor func macForwardBufferOnNAS() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PROBE_URL"]))
    let item = try #require(env["MYMEDIA_PROBE_ITEM"])
    let clip = try #require(try await client.clips([item]).first)
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    model.native.isMuted = true
    await model.open(clip)
    let info = try #require(model.info)
    let start = model.current
    let probe = FrameProbe()
    probe.follow(model.native.currentItem)
    var frameWidth = 0
    for _ in 0..<450 {
      try await Task.sleep(for: .milliseconds(200))
      probe.follow(model.native.currentItem)
      let nativeItem = try #require(probe.item)
      let time = nativeItem.currentTime()
      if frameWidth == 0,
        probe.output.pixelBufferAndDisplayTime(forItemTime: time).pixelBuffer != nil
      {
        frameWidth = Int(nativeItem.presentationSize.width)
      }
      model.tick()
      if model.buffer >= 295 && frameWidth > 0 && time.seconds > start + 1 { break }
    }
    print(
      "Mac buffer", model.buffer, "width", frameWidth, "time", model.native.currentTime().seconds,
      "start", start, "budget", info.playbackCacheMib)
    #expect(frameWidth > 0)
    #expect(model.native.currentTime().seconds > start + 1)
    #expect(model.buffer >= 295)
  }

  // Only use copies in an isolated library. Opening and seeking writes watch history.
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_REAL_PLAYBACK"] == "1"))
  @MainActor func realMediaPlaybackAndSeek() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PROBE_URL"]))
    let id = try #require(env["MYMEDIA_PROBE_ITEM"])
    let mode = try #require(env["MYMEDIA_EXPECT_MODE"])
    let width = try #require(Int(env["MYMEDIA_EXPECT_WIDTH"] ?? ""))
    let height = try env["MYMEDIA_EXPECT_HEIGHT"].map { try #require(Int($0)) }
    let requestedMode = env["MYMEDIA_PROBE_MODE"] ?? "auto"
    let clip = try #require(try await client.clips([id]).first)
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    model.native.isMuted = true
    await model.open(clip, mode: requestedMode, preload: true, fromStart: true)
    let info = try #require(model.info)
    try #require(info.mode == mode)
    let probe = FrameProbe()
    probe.follow(model.native.currentItem)
    model.native.isMuted = true
    model.pause(false)

    func frame(after target: Double) async throws {
      for _ in 0..<300 {
        try await Task.sleep(for: .milliseconds(100))
        model.tick()
        probe.follow(model.native.currentItem)
        let item = try #require(probe.item)
        let time = item.currentTime()
        if time.seconds > target + 0.25 && time.seconds < target + 15,
          let pixel = probe.output.pixelBufferAndDisplayTime(forItemTime: time).pixelBuffer
        {
          let actual = Int(pixel.encodedSize.width)
          let transfer = pixel.attachments.transferFunction
          print("NAS frame", mode, actual, time.seconds, transfer?.rawValue ?? "unknown")
          if env["MYMEDIA_EXPECT_PQ"] == "1" {
            #expect(transfer == .smpte_ST_2084_PQ)
          }
          #expect(actual == width)
          if let height { #expect(Int(pixel.encodedSize.height) == height) }
          return
        }
        if item.status == .failed { break }
      }
      let item = try #require(probe.item)
      Issue.record(
        "No decoded frame near \(target) s. Status \(item.status.rawValue), \(model.error)")
    }

    try await frame(after: 0)
    for target in [90.0, 15.0] {
      model.seek(target)
      try await frame(after: target)
    }
    model.pause(true)
    try await verifyPause(client, id: id, session: info.session, position: model.current)
  }

  private func verifyPause(
    _ client: PlaybackClient, id: String, session: String, position: Double
  ) async throws {
    for _ in 0..<50 {
      let reply = try await client.records("resume", item: id)
      if let row = reply.records.first, row.session == session {
        if abs(row.position - position) < 0.5 { return }
      }
      try await Task.sleep(for: .milliseconds(100))
    }
    Issue.record("No matching NAS pause checkpoint at \(position) s")
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_REAL_TRACKS"] == "1"))
  @MainActor func realMediaTrackSwitch() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PROBE_URL"]))
    let id = try #require(env["MYMEDIA_PROBE_ITEM"])
    let clip = try #require(try await client.clips([id]).first)
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    model.native.volume = 0
    await model.open(clip, preload: true, fromStart: true)
    let info = try #require(model.info)
    let url = try client.mediaURL(info)
    if let sample = env["MYMEDIA_CAPTION_TIME"] {
      let time = try #require(Double(sample))
      try #require(time.isFinite && time >= 0 && time < info.duration)
      let offset = Int(time) / 12 * 12
      for track in [0, 1] {
        model.track("sid", value: String(track + 1))
        #expect(model.subtitle == String(track + 1))
        let window = try await SubtitleWindow.load(url: url, track: track, start: offset)
        if env["MYMEDIA_BITMAP"] == "1" {
          let image = try #require(window.image(at: time))
          print("NAS bitmap", track, image.width, image.height)
          let pixels = try #require(image.dataProvider?.data) as Data
          #expect(pixels.contains { $0 != 0 })
        } else {
          let text = window.text(at: time)
          print("NAS text", track, text.count)
          #expect(!text.isEmpty)
        }
      }
      model.track("sid", value: "no")
      #expect(model.subtitle == "no")
    } else {
      try await verifyAudioReplacement(model, info: info)
    }
  }

  @MainActor private func verifyAudioReplacement(_ model: PlayerModel, info: SessionInfo)
    async throws
  {
    try #require(info.audio == "1")
    model.seek(45)
    for _ in 0..<200 where abs(model.native.currentTime().seconds - 45) > 1 {
      try await Task.sleep(for: .milliseconds(100))
      model.tick()
    }
    try #require(abs(model.native.currentTime().seconds - 45) < 1)
    model.track("aid", value: "2")
    for _ in 0..<300 where model.switchingAudio {
      try await Task.sleep(for: .milliseconds(100))
    }
    let next = try #require(model.info)
    try #require(next.session != info.session && next.audio == "2")
    model.pause(false)
    for _ in 0..<300 {
      try await Task.sleep(for: .milliseconds(100))
      model.tick()
      let time = model.native.currentTime().seconds
      if time > 45.25 && time < 50 {
        print("NAS audio switch", next.audio, next.mode, time)
        return
      }
    }
    Issue.record("Audio replacement failed to resume near 45 s")
  }
#endif
