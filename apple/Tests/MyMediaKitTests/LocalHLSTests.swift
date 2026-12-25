#if os(macOS)
  import AVFoundation
  import Foundation
  import MediaPlayerCore
  import Testing

  @testable import MyMediaKit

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
