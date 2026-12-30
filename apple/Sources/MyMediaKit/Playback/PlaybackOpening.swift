import AVFoundation
import MediaPlayerCore
import Observation

#if os(iOS)
  import UIKit
#endif

// Only the video URL changes. Keep watch progress, captions and the original
// HLS session alive so a failed MP4 read can return to the same position.
@MainActor @Observable final class BoostCopy {
  let original: String
  var task: Task<Void, Never>?
  var source: SessionInfo?
  var active = false

  init(original: String) {
    self.original = original
  }

  func activeSource(for session: SessionInfo) -> SessionInfo? {
    active && session.session == original ? source : nil
  }
}

extension PlayerModel {
  var canPrepareBoost: Bool {
    guard let info, offline == nil, hasClip, !finished, !ended, !switchingAudio,
      !native.isExternalPlaybackActive, info.url.hasSuffix("/index.m3u8"),
      ["remux", "audio"].contains(info.mode), let track = UInt32(audio), track > 0
    else { return false }
    return boostCopy?.active != true
  }

  func prepareBoost() {
    guard canPrepareBoost, boostCopy == nil, let info, let track = UInt32(audio) else { return }
    let request = BoostCopy(original: info.session)
    boostCopy = request
    notify("正在准备有声 3×，可继续观看", seconds: 2)
    request.task = Task { [weak self, client, clipID, discAngle] in
      do {
        let result = try await client.start(
          clipID, engine: "apple", mode: "compatible", audio: track - 1,
          angle: discAngle, title: info.discTitle)
        guard let self, boostCopy === request, !Task.isCancelled, !ended, !finished,
          self.info?.session == info.session, audio == String(track)
        else {
          if self?.boostCopy === request { self?.boostCopy = nil }
          await client.close(result.session)
          return
        }
        guard result.mode == "direct", result.url.hasSuffix("/compatible.mp4"),
          result.audio == String(track), result.externalAudio == info.externalAudio,
          abs(result.duration - info.duration) < 2
        else {
          await client.close(result.session)
          throw URLError(.cannotDecodeContentData)
        }
        request.source = result
        request.task = nil
        if holdLimitedByAudio {
          activateBoostCopy()
        } else {
          notify("已准备好有声 3×，在 2× 时长按画面使用", seconds: 3)
        }
      } catch {
        guard let self, boostCopy === request else { return }
        boostCopy = nil
        notify("有声 3× 准备失败，继续原速播放", seconds: 2)
      }
    }
  }

  func activateBoostCopy() {
    guard canPrepareBoost, let boostCopy, boostCopy.source != nil, holdLimitedByAudio,
      !paused, error.isEmpty, pendingSeek.destination == nil
    else { return }
    let time = native.currentTime().seconds
    if time.isFinite && time >= 0 { current = time }
    boostCopy.active = true
    stopHLSBuffer()
    reload()
    if !error.isEmpty { _ = recoverBoostCopy() }
  }

  func discardBoostCopy() {
    let previous = boostCopy
    boostCopy = nil
    previous?.task?.cancel()
    if let copy = previous?.source {
      Task { [client] in await client.close(copy.session) }
    }
  }

  func recoverBoostCopy() -> Bool {
    guard boostCopy?.active == true else { return false }
    discardBoostCopy()
    reload()
    notify("有声 3× 不可用，已切回原片源", seconds: 2)
    return true
  }
}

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
      if paused && !finished && (native.currentItem != nil || matroska != nil) {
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

extension PlayerModel {
  func load(_ result: SessionInfo) throws {
    if native.isExternalPlaybackActive { stopHLSBuffer() }
    let source = boostCopy?.activeSource(for: result) ?? result
    let url = try offline?.file ?? hlsBuffer?.url ?? client.mediaURL(source)
    recovery.motion()
    ready = false
    #if os(iOS)
      try preparePhonePlayback()
    #endif
    if let matroska, result.session == info?.session {
      if floating == nil { matroskaWindow.attach(matroska, to: self) }
      matroska.seek(to: current)
      updateMatroska()
      return
    }
    stopMatroska()
    let item = makePlayerItem(url: url, result: source)
    native.replaceCurrentItem(with: item)
    watchEnd(of: item)
    if let target = pendingSeek.destination {
      move(to: target)
    } else if current > 0 {
      move(to: current)
    }
    native.isMuted = audio == "no" || native.isMuted
    native.rate = effectiveRate
  }

  func reload() {
    guard let info else { return }
    buffer = 0
    throughput = 0
    mediaBitrate = 0
    recovery.resetBudget()
    error = ""
    do { try load(info) } catch { self.error = MediaIdentity.errorMessage(error) }
  }
}
