import AVFoundation
import Foundation
import SwiftUI
import Synchronization
import Testing

@testable import MediaPlayerCore
@testable import MyMediaKit

@Test @MainActor func matroskaUsesOnlyAutomaticSupportedSources() {
  var clip = Clip()
  clip.path = "episode.MKV"
  #expect(PlayerModel.prefersMatroska(clip, mode: "auto"))
  #expect(!PlayerModel.prefersMatroska(clip, mode: "compatible"))
  clip.videoCodec = "hevc"
  #expect(!PlayerModel.prefersMatroska(clip, mode: "auto"))
  clip.videoCodec = "H264"
  clip.videoWidth = 3840
  #expect(!PlayerModel.prefersMatroska(clip, mode: "auto"))
  clip.videoWidth = 1920
  clip.path = "episode.mp4"
  #expect(!PlayerModel.prefersMatroska(clip, mode: "auto"))
  clip.container = "matroska"
  #expect(PlayerModel.prefersMatroska(clip, mode: "auto"))
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_INDEXED_MKV"] != nil))
  @MainActor func indexedMatroskaDecodesAndSeeksWithoutAnAudioDevice() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let item = try #require(env["MYMEDIA_INDEXED_MKV"])
    let info = try await client.start(item, engine: "apple", mode: "direct")
    do {
      try await VideoDecoder.$requireHardware.withValue(false) {
        let buffer = DirectBuffer(
          origin: try client.mediaURL(info), duration: info.duration, capacity: 2 << 20,
          mode: "memory")
        defer { buffer.stop() }
        let player = try await MatroskaPlayer(buffer: buffer, audioIndex: 0)
        defer { player.stop() }
        #expect(player.size == CGSize(width: 320, height: 180))
        player.promote(capacity: 4 << 20)
        #expect(buffer.capacity == 4 << 20)
        player.seek(to: 1)
        player.seek(to: 4.375)
        let timeline = try #require(player.output)
        let format = try #require(AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2))
        try timeline.engine.enableManualRenderingMode(
          .offline, format: format, maximumFrameCount: 1024)
        let deadline = ContinuousClock.now + .seconds(15)
        while !player.failed && player.ahead < 0.5 && ContinuousClock.now < deadline {
          try await Task.sleep(for: .milliseconds(20))
        }
        try #require(player.ready && !player.failed && !player.ended)
        #expect(player.current == 4.375)
        try verifyRenderedAudio(player, timeline: timeline, format: format)
        let preview = try await player.preview(at: 8.25)
        #expect(preview.width == 320 && preview.height == 180)
        player.seek(to: .nan)
        #expect(player.failed && !player.ready)
      }
    } catch {
      await client.close(info.session)
      throw error
    }
    await client.close(info.session)
  }

  @MainActor private func verifyRenderedAudio(
    _ player: MatroskaPlayer, timeline: MatroskaOutput, format: AVAudioFormat
  ) throws {
    let pcm = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 1024))
    player.update(rate: 2, volume: 1)
    var audible = false
    for _ in 0..<8 {
      let result = try timeline.engine.renderOffline(1024, to: pcm)
      try #require(result == .success)
      if case .float(let samples) = pcm.channelData(0) {
        for index in 0..<samples.count where abs(samples[index]) > 0.001 {
          audible = true
          break
        }
      }
      try timeline.render()
    }
    player.update(rate: 0, volume: 0)
    #expect(audible && player.current > 4.375)
  }

  // Use a seekable H.264 / stereo AAC MKV with sound at 45–65 s.
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_MKV_ITEM"] != nil))
  @MainActor func liveMatroskaHoldSeekAndFallback() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_MKV_URL"]))
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    let item = try #require(env["MYMEDIA_MKV_ITEM"])
    let clips = try await client.clips([item])
    let clip = try #require(clips.first { $0.id == item })
    model.reviewAt = 45
    model.native.isMuted = true
    model.setVolume(0)
    await model.open(clip)
    let direct = try #require(model.matroska)
    model.setRate(2)
    for _ in 0..<250 where !direct.ready {
      try await Task.sleep(for: .milliseconds(20))
      model.tick()
    }
    try #require(direct.ready && !direct.failed)
    try await render(VideoSurface(player: model, standardRange: false, revision: UUID()))
    #expect(direct.display.isReadyForDisplay && model.videoSize == direct.size)
    try await checkHold(model, direct: direct)
    let session = try #require(model.info?.session)
    model.pause(true)
    for target in [20.0, 58, 17, 52.375] { model.seek(target) }
    for _ in 0..<250 where model.pendingSeek.destination != nil {
      try await Task.sleep(for: .milliseconds(20))
      model.tick()
    }
    #expect(direct.ready && model.paused && model.pendingSeek.destination == nil)
    #expect(abs(model.current - 52.375) < 0.035)
    #expect(try await direct.preview(at: 45).width <= 320)
    // Invalidate just the decoder timeline. Recovery must reuse the last model
    // position, even with the audio clock stopped and no native item yet.
    direct.seek(to: .nan)
    try #require(direct.failed)
    model.tick(now: .now + .seconds(1))
    await model.audioTask?.value
    #expect(model.matroska == nil && model.native.currentItem != nil)
    #expect(model.native.isMuted && model.paused && model.info?.session != session)
    #expect(abs(model.current - 52.375) < 0.035)
  }

  @MainActor private func checkHold(_ model: PlayerModel, direct: MatroskaPlayer) async throws {
    let session = try #require(model.info?.session)
    let pitch = try #require(direct.output?.pitch)
    let frames = Mutex(0)
    try pitch.installAudioTap(onBus: 0, bufferSize: 480, format: nil) { buffer, _ in
      if case .float(let samples) = buffer.channelData(0) {
        for index in 0..<samples.count where abs(samples[index]) > 0.0001 {
          frames.withLock { $0 += buffer.frameLength }
          break
        }
      }
    }
    let gesture = PlaybackGestures(
      model: model, locked: false, seconds: 15, volume: .constant(0),
      dimming: .constant(0), visible: .constant(false), interaction: .constant(.distantPast))
    for holding in [false, true, false] {
      await gesture.updateHold(holding)
      try await Task.sleep(for: .milliseconds(350))
      let start = direct.current
      let initial = frames.withLock { $0 }
      let clock = ContinuousClock.now
      try await Task.sleep(for: .seconds(1))
      let rate = (direct.current - start) / (clock.duration(to: .now) / .seconds(1))
      #expect(abs(rate - (holding ? 3 : 2)) < 0.25)
      let active = frames.withLock { $0 } - initial
      print("MKV", start, "rate", rate, "non-silent audio frames", active)
      #expect(active > 16000)
      #expect(model.info?.session == session && !model.holdLimitedByAudio)
    }
    pitch.removeTap(onBus: 0)
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_INDEXED_MKV"] != nil))
  @MainActor func matroskaPausedSeekRetainsPositionWhenReturningToSystemPlayer() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let item = try #require(env["MYMEDIA_INDEXED_MKV"])
    let clip = try #require(try await client.clips([item]).first)
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    model.reviewAt = 1
    model.native.isMuted = true
    await model.open(clip, mode: "remux", preload: true)
    try #require(model.info != nil)
    let info = try await client.start(item, engine: "apple", mode: "direct")
    await client.close(try #require(model.info?.session))
    model.stopHLSBuffer()
    model.native.replaceCurrentItem(with: nil)
    model.info = info
    model.audio = "1"
    let buffer = DirectBuffer(
      origin: try client.mediaURL(info), duration: info.duration, capacity: 2 << 20, mode: "memory")
    let direct = try await MatroskaPlayer(buffer: buffer, audioIndex: 0)
    model.matroska = direct
    try await VideoDecoder.$requireHardware.withValue(false) {
      try model.load(info)
      model.seek(5.375)
      let deadline = ContinuousClock.now + .seconds(12)
      while !direct.failed && !direct.ready && ContinuousClock.now < deadline {
        try await Task.sleep(for: .milliseconds(25))
      }
      try #require(direct.ready && !model.needsSystemPlayer)
      model.tick(now: .now + .seconds(1))
      #expect(model.paused && model.videoSize == direct.size)
      try await render(VideoSurface(player: model, standardRange: false, revision: UUID()))
      try verifyPictureInPicture(model, duration: info.duration)
      direct.seek(to: .nan)
      #expect(model.needsSystemPlayer)
      model.tick(now: .now + .seconds(2))
      await model.audioTask?.value
      #expect(model.matroska == nil && model.native.currentItem != nil)
      #expect(model.paused && abs(model.current - 5.375) < 0.035)
    }
  }

  @MainActor private func verifyPictureInPicture(_ model: PlayerModel, duration: Double) throws {
    guard let controller = model.floating else { return }
    let delegate = model.matroskaWindow
    let range = delegate.pictureInPictureControllerTimeRangeForPlayback(controller)
    #expect(abs(range.duration.seconds - duration) < 0.01)
    #expect(delegate.pictureInPictureControllerIsPlaybackPaused(controller))
    delegate.pictureInPictureController(controller, setPlaying: false)
    delegate.pictureInPictureController(controller, skipByInterval: .invalid) {}
    #expect(model.paused)
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_INDEXED_MKV"] != nil))
  @MainActor func preparedBoostKeepsOriginalSessionAndRecoversAfterFailure() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let item = try #require(env["MYMEDIA_INDEXED_MKV"])
    let clip = try #require(try await client.clips([item]).first)
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    model.reviewAt = 0
    model.native.isMuted = true
    await model.open(clip, mode: "remux", preload: true)
    let original = try #require(model.info)
    model.audio = "1"
    try #require(model.canPrepareBoost)
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: [clip], mode: "auto", model: model)
    try await render(screen.optionsDrawer(.speed))
    try await render(screen.optionsDrawer(.timer))
    try await render(screen.screenLock)
    model.prepareBoost()
    let copy = try #require(model.boostCopy)
    await copy.task?.value
    let compatible = try #require(copy.source)
    #expect(!copy.active && copy.activeSource(for: original) == nil)
    try await render(screen.optionsDrawer(.speed))
    model.pause(false)
    model.setRate(3, boost: true)
    #expect(copy.active && copy.activeSource(for: original)?.session == compatible.session)
    #expect(copy.activeSource(for: compatible) == nil && model.info?.session == original.session)
    model.pause(true)
    #expect(model.recoverBoostCopy())
    #expect(model.boostCopy == nil && !model.recoverBoostCopy())
    #expect(model.info?.session == original.session && model.error.isEmpty)
  }
#endif
