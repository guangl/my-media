import AVFoundation
import MediaPlayerCore

extension PlayerModel {
  // Container metadata can outlast the playable tracks. A seek invalidates
  // any queued end notification, even when the player item stays the same.
  func watchEnd(of item: AVPlayerItem) {
    endTask?.cancel()
    let events = NotificationCenter.default.notifications(
      named: AVPlayerItem.didPlayToEndTimeNotification, object: item
    ).map { _ in true }
    endTask = Task { [weak self, weak item] in
      for await _ in events {
        guard !Task.isCancelled, let self, let item, item === native.currentItem else { return }
        // The old timeline can post an end notification during an in-flight scrub.
        guard !finished, !paused, error.isEmpty, pendingSeek.destination == nil else { continue }
        let end = item.currentTime().seconds
        if end.isFinite && end > 0 { current = end }
        finishPlayback()
        return
      }
    }
  }

  func reachedEnd(of item: AVPlayerItem, at time: Double) -> Bool {
    let duration = item.duration.seconds
    guard ready, duration.isFinite, duration > 0 else { return false }
    if info?.duration != duration { info?.duration = duration }
    return time.isFinite && time >= duration
  }

  func finishPlayback() {
    pendingSeek.invalidate()
    ended = true
    restoreRewindCaption()
    waiting = false
    pause(true)
  }

  func handlePlaybackFailure(_ item: AVPlayerItem) -> Bool {
    if (item.status == .failed || native.isExternalPlaybackActive) && recoverBoostCopy() {
      return true
    }
    if directBuffer != nil && (item.status == .failed || native.isExternalPlaybackActive) {
      bypassDirectBuffer = true
      if item.status == .failed { reportFault(.buffer) }
      reload()
      return true
    }
    if hlsBuffer != nil && (item.status == .failed || native.isExternalPlaybackActive) {
      stopHLSBuffer()
      reload()
      return true
    }
    if item.status == .failed {
      reportFault(.native)
      error = item.error.map(MediaIdentity.errorMessage) ?? "系统播放器无法播放此视频"
      return true
    }
    return false
  }

  func reportFault(_ fault: PlaybackClient.Fault) {
    guard offline == nil, let session = info?.session, !session.isEmpty else { return }
    Task { [client] in await client.report(fault, session: session) }
  }

  func playbackSample(_ request: WatchRequest) -> PlaybackSample? {
    guard offline == nil else { return nil }
    let rate = mediaBitrate
    return PlaybackSample(
      session: request.session, sequence: request.sequence, buffer: buffer, bitrate: rate,
      drops: nativeDrops, prefetched: directBuffer?.ahead,
      state: paused ? "paused" : waiting ? "waiting" : "playing")
  }

  static func mediaRate(video: Double, audio: Double) -> Double {
    guard video.isFinite, video > 0 else { return 0 }
    return video + (audio.isFinite && audio > 0 ? audio : 0)
  }

  // Our HLS playlists switch to silent trick play above 2×. Inspect the
  // current item too, since a reload can replace the stream during a hold.
  var holdLimitedByAudio: Bool {
    guard temporary, let boostRate, boostRate > 2 else { return false }
    if let item = native.currentItem {
      if let asset = item.asset as? AVURLAsset, MediaSource(url: asset.url).delivery == .hls {
        return true
      }
      return item.status == .readyToPlay && !item.canPlayFastForward
    }
    return offline == nil && info?.url.hasSuffix("/index.m3u8") == true
  }

  var cap: Int { max(16, limit) }
  var primingSeek: Bool { pendingSeek.priming }
  var accelerating: Bool { temporary && actualSpeed > speed }

  var actualSpeed: Double {
    if scanDirection > 0 { return 2 }
    guard temporary else { return speed }
    if let boostRate { return holdLimitedByAudio ? 2 : boostRate }
    let rate = UserDefaults.standard.double(forKey: "holdRate")
    return (0.5...2).contains(rate) ? rate : 2
  }
  var policy: BufferPolicy {
    let source = info?.bitrate ?? 0
    return BufferPolicy(
      limitMiB: cap, speed: actualSpeed, bitrate: source > 0 ? source : mediaBitrate,
      throughput: throughput)
  }

  var nativeBufferSeconds: Double {
    hlsBuffer == nil && directBuffer == nil
      ? policy.forwardSeconds : min(18 * actualSpeed, policy.forwardSeconds)
  }

  var effectiveRate: Float { paused || primingSeek ? 0 : Float(actualSpeed) }

  func clearBoost() {
    temporary = false
    boostRate = nil
  }

  func setRate(_ value: Double, boost: Bool = false) {
    if boost {
      temporary = true
      boostRate = value > 1 ? min(value, 3) : nil
      if holdLimitedByAudio { activateBoostCopy() }
    } else {
      clearBoost()
      speed = min(2, max(0.5, value))
    }
    if matroska != nil {
      updateMatroska()
      return
    }
    let rate = effectiveRate
    if native.rate != rate { native.rate = rate }
  }

  func updatePauseOutput() {
    if matroska != nil {
      updateMatroska()
      return
    }
    native.rate = effectiveRate
  }

  func setVolume(_ value: Double) {
    native.volume = Float(value)
    updateMatroska()
  }

}

extension PlayerModel {
  func updateOutput(time: Double, now: ContinuousClock.Instant) -> Bool? {
    var done = false
    if let matroska {
      if needsSystemPlayer {
        returnToSystemPlayer()
        return nil
      }
      ready = matroska.ready
      buffer = matroska.ahead
      done = matroska.ended
    } else if let item = native.currentItem {
      if handlePlaybackFailure(item) { return nil }
      updateNative(item, time: time, now: now)
      done = reachedEnd(of: item, at: time)
    }
    return done
  }

  func updateNative(_ item: AVPlayerItem, time: Double, now: ContinuousClock.Instant) {
    if let range = item.loadedTimeRanges.first(where: {
      $0.timeRangeValue.containsTime(item.currentTime())
    }) {
      buffer = max(0, range.timeRangeValue.end.seconds - time)
    } else {
      buffer = 0
    }
    if measured.map({ $0.duration(to: now) > .seconds(1) }) ?? true {
      measured = now
      Task {
        let log = await item.accessLog
        if item === native.currentItem {
          let event = log?.events.last
          nativeDrops = event?.numberOfDroppedVideoFrames
          throughput = max(0, event?.observedBitrate ?? 0)
          mediaBitrate = Self.mediaRate(
            video: event?.averageVideoBitrate ?? 0, audio: event?.averageAudioBitrate ?? 0)
        }
      }
    }
    if item.status == .readyToPlay { ready = true }
    item.preferredForwardBufferDuration = nativeBufferSeconds
    if let directBuffer {
      buffer = directBuffer.update(
        time: time, seconds: 300 * actualSpeed, native: buffer,
        playing: !paused && pendingSeek.destination == nil && buffer >= 3)
    }
    if let hlsBuffer, pendingSeek.destination == nil {
      let cached = hlsBuffer.update(
        time: time, seconds: policy.forwardSeconds, playing: !paused && buffer >= 5)
      buffer = max(buffer, cached)
    }
  }
}
