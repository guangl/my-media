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
