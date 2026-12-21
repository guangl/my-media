import AVFoundation

extension PlayerModel {
  func reportFault(_ fault: PlaybackClient.Fault) {
    guard offline == nil, let session = info?.session, !session.isEmpty else { return }
    Task { [client] in await client.report(fault, session: session) }
  }

  func playbackSample(_ request: WatchRequest) -> PlaybackSample? {
    guard offline == nil else { return nil }
    let rate = mediaBitrate
    return PlaybackSample(
      session: request.session, sequence: request.sequence, buffer: buffer, bitrate: rate)
  }

  static func mediaRate(video: Double, audio: Double) -> Double {
    guard video.isFinite, video > 0 else { return 0 }
    return video + (audio.isFinite && audio > 0 ? audio : 0)
  }

  var actualSpeed: Double {
    if scanDirection > 0 { return 2 }
    guard temporary else { return speed }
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
    hlsBuffer == nil ? policy.forwardSeconds : min(18 * actualSpeed, policy.forwardSeconds)
  }

  var effectiveRate: Float { paused || primingSeek ? 0 : Float(actualSpeed) }

  func setRate(_ value: Double, boost: Bool = false) {
    temporary = boost
    if !boost { speed = min(2, max(0.5, value)) }
    native.rate = effectiveRate
  }

  func updatePauseOutput() {
    native.rate = effectiveRate
  }

  func setVolume(_ value: Double) {
    native.volume = Float(value)
  }

}

extension PlayerModel {
  func negotiate(_ clip: Clip, mode: String, preferences: TrackPreferences) async throws
    -> SessionInfo
  {
    try await client.startPreferred(clip.id, engine: "apple", mode: mode, preferences: preferences)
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
    if let hlsBuffer, pendingSeek.destination == nil {
      let cached = hlsBuffer.update(
        time: time, seconds: policy.forwardSeconds, playing: !paused && buffer >= 5)
      buffer = max(buffer, cached)
    }
  }
}

extension PlayerModel {
  // Keep the original video samples. Shift only the selected audio track,
  // clipping to the video timeline so end-of-episode detection stays intact.
  static func alignedAsset(_ source: AVAsset, milliseconds: Int, selection: Int = 1) async throws
    -> AVMutableComposition
  {
    let duration = try await source.load(.duration)
    let audio = try await source.loadTracks(withMediaType: .audio)
    guard duration.isNumeric, audio.indices.contains(selection - 1) else {
      throw URLError(.unsupportedURL)
    }
    let track = audio[selection - 1]
    let shift = CMTime(value: Int64(milliseconds), timescale: 1000)
    let span = try await track.load(.timeRange)
    let start = max(span.start, .zero - shift)
    let end = min(span.end, duration - shift)
    guard end > start else { throw URLError(.badServerResponse) }
    let asset = AVMutableComposition()
    let videos = try await source.loadTracks(withMediaType: .video)
    guard videos.count == 1, let video = videos.first,
      let visual = asset.addMutableTrack(
        withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid)
    else { throw URLError(.unsupportedURL) }
    let videoRange = try await video.load(.timeRange)
    visual.preferredTransform = try await video.load(.preferredTransform)
    try visual.insertTimeRange(videoRange, of: video, at: videoRange.start)
    guard
      let output = asset.addMutableTrack(
        withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid)
    else { throw URLError(.cannotCreateFile) }
    try output.insertTimeRange(CMTimeRange(start: start, end: end), of: track, at: start + shift)
    return asset
  }

  func alignNativeAudio() {
    syncTask?.cancel()
    guard let original = native.currentItem,
      let source = syncSource ?? original.asset as? AVURLAsset
    else { return }
    syncSource = source
    let delay = audioDelay
    let selection = offline != nil ? Int(audio) ?? 1 : 1
    syncTask = Task { [weak self] in
      do {
        try await Task.sleep(for: .milliseconds(220))
        let asset: AVAsset
        if delay == 0 {
          asset = source
        } else {
          asset = try await Self.alignedAsset(source, milliseconds: delay, selection: selection)
        }
        guard !Task.isCancelled, let self, native.currentItem === original, let info else {
          return
        }
        let item = AVPlayerItem(asset: asset)
        item.appliesPerFrameHDRDisplayMetadata = true
        item.audioTimePitchAlgorithm = .spectral
        item.preferredForwardBufferDuration = original.preferredForwardBufferDuration
        pendingSeek = PendingSeek()
        ready = false
        native.replaceCurrentItem(with: item)
        seekNative(info, interactive: false)
        native.rate = effectiveRate
        syncProblem = false
      } catch {
        guard !Task.isCancelled, let self, native.currentItem === original else { return }
        syncProblem = true
        // HLS has no editable AVAsset tracks. Request a seekable MP4 of the
        // selected stream and apply the same AVComposition on that timeline.
        if offline == nil, delay != 0, info?.url.hasSuffix("/index.m3u8") == true, !switchingAudio {
          switchOnlineAudio(audio, compatible: true)
        }
      }
    }
  }
}
