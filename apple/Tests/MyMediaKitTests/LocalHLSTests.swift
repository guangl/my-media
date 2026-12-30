#if os(macOS)
  import AVFoundation
  import Foundation
  import MediaPlayerCore
  import MediaToolbox
  import SwiftUI
  import Synchronization
  import Testing

  @testable import MyMediaKit

  private let audibleFrames = Mutex(0)

  @MainActor private func measureAudio(_ item: AVPlayerItem) throws {
    var callbacks = MTAudioProcessingTapCallbacks(
      version: kMTAudioProcessingTapCallbacksVersion_0, clientInfo: nil, init: nil,
      finalize: nil, prepare: nil, unprepare: nil,
      process: { @Sendable tap, count, _, data, produced, flags in
        guard MTAudioProcessingTapGetSourceAudio(tap, count, data, flags, nil, produced) == 0,
          produced.pointee > 0, let buffer = UnsafeMutableAudioBufferListPointer(data).first,
          let bytes = buffer.mData
        else { return }
        let samples = UnsafeRawBufferPointer(start: bytes, count: Int(buffer.mDataByteSize))
        if samples.contains(where: { $0 != 0 }) {
          audibleFrames.withLock { $0 += produced.pointee }
        }
      })
    var tap: MTAudioProcessingTap?
    let status = MTAudioProcessingTapCreate(
      kCFAllocatorDefault, &callbacks, kMTAudioProcessingTapCreationFlag_PostEffects, &tap)
    try #require(status == 0)
    let input = AVMutableAudioMixInputParameters(track: nil)
    input.audioTapProcessor = tap
    let mix = AVMutableAudioMix()
    mix.inputParameters = [input]
    item.audioMix = mix
  }

  @Suite(.serialized) struct PlaybackAudioTests {
    // Use a 20+ second video with continuous audio, either an HTTP VOD playlist or an MP4.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_HOLD_URL"] != nil))
    @MainActor func livePlaybackHoldAudio() async throws {
      let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_HOLD_URL"])
      let url = try #require(URL(string: path))
      let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
      defer { model.close() }
      var info = SessionInfo()
      info.url = url.path
      model.info = info
      let item = model.makePlayerItem(url: url, result: info)
      try measureAudio(item)
      model.native.volume = 0.01
      model.native.replaceCurrentItem(with: item)
      model.paused = false
      model.setRate(2)
      for _ in 0..<200 where item.currentTime().seconds < 0.1 {
        try await Task.sleep(for: .milliseconds(40))
      }
      try #require(item.status == .readyToPlay)
      let gesture = PlaybackGestures(
        model: model, locked: false, seconds: 15, volume: .constant(1),
        dimming: .constant(0), visible: .constant(false), interaction: .constant(.distantPast))
      for holding in [false, true, false] {
        await gesture.updateHold(holding)
        try await Task.sleep(for: .milliseconds(400))
        let start = item.currentTime().seconds
        let clock = ContinuousClock.now
        let initial = audibleFrames.withLock { $0 }
        try await Task.sleep(for: .seconds(1))
        let frames = audibleFrames.withLock { $0 } - initial
        let rate = (item.currentTime().seconds - start) / (clock.duration(to: .now) / .seconds(1))
        let expected = holding && MediaSource(url: url).delivery != .hls ? 3.0 : 2.0
        print("hold", holding, "measured rate", rate, "non-silent audio frames", frames)
        #expect(frames > 16_000)
        #expect(abs(rate - expected) < 0.25)
      }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BOOST_ITEM"] != nil))
    @MainActor func livePlaybackPreparesAudibleBoostWithoutReplacingWatchSession() async throws {
      let env = ProcessInfo.processInfo.environment
      let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
      let model = PlayerModel(client: client, downloads: nil)
      defer { model.close() }
      var clip = Clip()
      clip.id = try #require(env["MYMEDIA_BOOST_ITEM"])
      model.reviewAt = 0
      model.native.volume = 0.01
      await model.open(clip)
      let original = try #require(model.info?.session)
      let first = try #require(model.native.currentItem)
      model.setRate(2)
      for _ in 0..<200 where first.currentTime().seconds < 0.2 {
        try await Task.sleep(for: .milliseconds(40))
      }
      try #require(model.canPrepareBoost)
      model.prepareBoost()
      let request = try #require(model.boostCopy)
      model.prepareBoost()
      #expect(model.boostCopy === request)
      await request.task?.value
      try #require(request.source != nil)
      #expect(model.native.currentItem === first)
      let start = first.currentTime().seconds
      model.setRate(3, boost: true)
      let replacement = try #require(model.native.currentItem)
      try #require(replacement !== first && request.active)
      try measureAudio(replacement)
      #expect(model.info?.session == original && abs(model.current - start) < 0.25)
      for _ in 0..<200 where replacement.currentTime().seconds < start + 0.6 {
        try await Task.sleep(for: .milliseconds(40))
        model.tick()
      }
      try #require(replacement.status == .readyToPlay && model.native.currentItem === replacement)
      let position = replacement.currentTime().seconds
      let clock = ContinuousClock.now
      let initial = audibleFrames.withLock { $0 }
      try await Task.sleep(for: .seconds(1))
      let frames = audibleFrames.withLock { $0 } - initial
      let rate =
        (replacement.currentTime().seconds - position) / (clock.duration(to: .now) / .seconds(1))
      print("compatible MP4", rate, "non-silent audio frames", frames)
      #expect(abs(rate - 3) < 0.25 && frames > 16_000)
      model.setRate(model.speed)
      #expect(model.native.rate == 2 && !model.temporary)
      model.tick()
      #expect(model.recoverBoostCopy())
      #expect(model.info?.session == original && model.boostCopy == nil)
      model.setRate(3, boost: true)
      #expect(model.effectiveRate == 2 && model.holdLimitedByAudio)
    }

  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_HLS_ITEM"] != nil))
  @MainActor func livePlaybackLocalHLS() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let info = try await client.start(try #require(env["MYMEDIA_HLS_ITEM"]), engine: "apple")
    let source = MediaSource(url: try client.mediaURL(info))
    #expect(source.delivery == .hls)
    let item = source.item()
    let player = AVPlayer(playerItem: item)
    player.isMuted = true
    defer { player.replaceCurrentItem(with: nil) }
    for _ in 0..<150 where item.status == .unknown {
      try await Task.sleep(for: .milliseconds(100))
    }
    try #require(item.status == .readyToPlay)
    let moved = await player.seek(
      to: CMTime(seconds: 2, preferredTimescale: 600),
      toleranceBefore: .zero, toleranceAfter: .zero)
    #expect(moved)
    player.play()
    for _ in 0..<100 where player.currentTime().seconds < 2.2 {
      try await Task.sleep(for: .milliseconds(100))
    }
    #expect(player.currentTime().seconds >= 2.2)
    player.pause()
    await client.close(info.session)
  }
#endif
