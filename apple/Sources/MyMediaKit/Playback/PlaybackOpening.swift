import AVFoundation
import MediaPlayerCore

#if os(iOS)
  import UIKit
#endif

extension PlayerModel {
  func negotiate(_ clip: Clip, mode: String, preferences: TrackPreferences) async throws
    -> SessionInfo
  {
    try await client.startPreferred(clip.id, engine: "apple", mode: mode, preferences: preferences)
  }

  func makePlayerItem(url: URL, result: SessionInfo) -> AVPlayerItem {
    directBuffer?.stop()
    directBuffer = nil
    let source = MediaSource(url: url)
    if source.delivery == .progressive, offline == nil, result.mode == "direct",
      !native.isExternalPlaybackActive,
      !bypassDirectBuffer, ["memory", "disk", "hybrid"].contains(result.playbackCacheMode),
      (16...2048).contains(result.playbackCacheMib), ["http", "https"].contains(url.scheme)
    {
      directBuffer = DirectBuffer(
        origin: url, duration: result.duration,
        capacity: bufferCapacity, mode: cache)
    }
    return source.item(buffer: directBuffer, forwardSeconds: nativeBufferSeconds)
  }
}

#if os(iOS)
  // Session negotiation can outlive the foreground grace period, before
  // AVPlayer has an item that can keep playback alive.
  @MainActor final class PlaybackOpeningTask {
    private var identifier = UIBackgroundTaskIdentifier.invalid
    private let end: (UIBackgroundTaskIdentifier) -> Void

    init(
      begin: (@escaping @MainActor @Sendable () -> Void) -> UIBackgroundTaskIdentifier = {
        UIApplication.shared.beginBackgroundTask(withName: "Open playback", expirationHandler: $0)
      },
      end: @escaping (UIBackgroundTaskIdentifier) -> Void = {
        UIApplication.shared.endBackgroundTask($0)
      }
    ) {
      self.end = end
      identifier = begin { [weak self] in self?.finish() }
    }

    func finish() {
      guard identifier != .invalid else { return }
      let task = identifier
      identifier = .invalid
      end(task)
    }
  }

  extension PlayerModel {
    func preparePhonePlayback() throws {
      native.audiovisualBackgroundPlaybackPolicy = .continuesIfPossible
      if !UIApplication.shared.isProtectedDataAvailable { paused = true }
      if !paused { try preparePlaybackAudio() }
    }

    // A preloaded episode has no audio session until its first resume.
    func canResumePhonePlayback(remote: Bool) -> Bool {
      if !UIApplication.shared.isProtectedDataAvailable {
        guard remote, ready, !finished, !ended, reviewAt == nil else { return false }
      }
      if paused && !finished && native.currentItem != nil {
        do {
          try preparePlaybackAudio()
        } catch {
          self.error = MediaIdentity.errorMessage(error)
          return false
        }
      }
      return true
    }

    private func preparePlaybackAudio() throws {
      let session = AVAudioSession.sharedInstance()
      if session.category != .playback || session.mode != .moviePlayback {
        try session.setCategory(.playback, mode: .moviePlayback)
      }
      try? session.setSupportsMultichannelContent(true)
    }
  }
#endif
