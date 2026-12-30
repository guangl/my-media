import AVFoundation
import MediaPlayerCore
import VideoToolbox

extension PlayerModel {
  func onlineSession(_ clip: Clip, mode: String, preferences: TrackPreferences, preload: Bool)
    async throws -> SessionInfo
  {
    if let direct = try await openMatroska(
      clip, mode: mode, preferences: preferences, preload: preload)
    {
      return direct
    }
    try Task.checkCancellation()
    guard !finished else { throw CancellationError() }
    return try await negotiate(clip, mode: mode, preferences: preferences)
  }

  var needsSystemPlayer: Bool {
    guard let matroska else { return false }
    // A truncated stream must not mark a partially watched episode complete.
    let prematureEnd = matroska.ended && (info?.duration ?? 0) - matroska.current > 2
    return matroska.failed || prematureEnd || native.isExternalPlaybackActive
  }

  func failRecovery() {
    stopMatroska()
    error = trackError
  }

  static func prefersMatroska(_ clip: Clip, mode: String) -> Bool {
    guard mode == "auto", clip.videoWidth <= 1920, clip.videoHeight <= 1088,
      ["", "h264", "h.264", "avc", "avc1"].contains(clip.videoCodec.lowercased())
    else { return false }
    return clip.path.lowercased().hasSuffix(".mkv")
      || ["mkv", "matroska", "matroska,webm"].contains(clip.container.lowercased())
  }

  // Explicit direct mode uses the existing Apple session, including its
  // selected track, subtitle URLs and watch key. Never pass an MKV to AVPlayer.
  func openMatroska(_ clip: Clip, mode: String, preferences: TrackPreferences, preload: Bool)
    async throws -> SessionInfo?
  {
    #if os(iOS)
      if AVAudioSession.sharedInstance().currentRoute.outputs.contains(where: {
        $0.portType == .airPlay
      }) {
        return nil
      }
    #endif
    guard Self.prefersMatroska(clip, mode: mode), !native.isExternalPlaybackActive,
      VTIsHardwareDecodeSupported(kCMVideoCodecType_H264),
      let result = try? await negotiate(clip, mode: "direct", preferences: preferences)
    else { return nil }
    if result.mode == "direct", result.url.hasSuffix("/original"),
      let track = Int(result.audio), track > 0, track <= result.embeddedAudioCount,
      let origin = try? client.mediaURL(result), !finished, !Task.isCancelled
    {
      applyCachePolicy(result, preload: preload)
      let buffer = DirectBuffer(
        origin: origin, duration: result.duration, capacity: bufferCapacity, mode: cache)
      if let player = try? await MatroskaPlayer(buffer: buffer, audioIndex: track - 1),
        !finished, !Task.isCancelled
      {
        matroska = player
        return result
      }
      buffer.stop()
    }
    await client.close(result.session)
    try Task.checkCancellation()
    guard !finished else { throw CancellationError() }
    return nil
  }

  func stopMatroska() {
    guard let matroska else { return }
    stopPictureInPicture()
    matroska.stop()
    self.matroska = nil
  }

  func updateMatroska() {
    guard let matroska else { return }
    matroska.update(rate: effectiveRate, volume: native.isMuted ? 0 : native.volume)
    floating?.invalidatePlaybackState()
  }

  func returnToSystemPlayer() {
    guard let matroska, !switchingAudio, !finished else { return }
    if matroska.ready { current = matroska.current }
    matroska.stop()
    switchOnlineAudio(audio, recovering: true)
  }

  var videoSize: CGSize {
    matroska?.size ?? native.currentItem?.presentationSize ?? .zero
  }
}
