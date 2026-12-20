import AVFoundation

extension PlayerModel {
  func playbackSample(_ request: WatchRequest) -> PlaybackSample? {
    guard offline == nil else { return nil }
    let rate =
      mpv.map {
        Self.mediaRate(video: $0.number("video-bitrate"), audio: $0.number("audio-bitrate"))
      } ?? mediaBitrate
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
    BufferPolicy(
      limitMiB: cap, speed: actualSpeed, bitrate: info?.bitrate ?? 0, throughput: throughput)
  }

  var effectiveRate: Float { paused || primingSeek ? 0 : Float(actualSpeed) }

  func setRate(_ value: Double, boost: Bool = false) {
    temporary = boost
    if !boost { speed = min(2, max(0.5, value)) }
    if let mpv {
      mpv.set("speed", String(actualSpeed))
      return
    }
    native.rate = effectiveRate
  }

  func updatePauseOutput() {
    if let mpv {
      mpv.set("pause", paused ? "yes" : "no")
      mpv.set("speed", String(actualSpeed))
      return
    }
    native.rate = effectiveRate
  }

  func draw() {
    if let frame = mpv?.frame(view: renderPixels) {
      image = frame
      #if os(macOS)
        softwarePip?.submit(frame)
      #endif
    }
  }

  func setVolume(_ value: Double) {
    native.volume = Float(value)
    mpv?.set("volume", String(value * 100))
  }

}

extension PlayerModel {
  func drawWithoutDisplayLink() {
    // Display callbacks may stop when the source window is hidden or minimised.
    if let tick = mpv?.lastDisplayTick, !paused, tick.duration(to: .now) < .milliseconds(120) {
      return
    }
    draw()
  }

  func configureBuffer(_ mpv: MPV) {
    mpv.set("demuxer-cache-dir", URL.cachesDirectory.path)
    mpv.set("demuxer-cache-unlink-files", "immediate")
    mpv.set("cache-on-disk", cache == "memory" ? "no" : "yes")
    mpv.set("demuxer-max-bytes", "\(policy.forwardMiB)MiB")
    mpv.set("demuxer-max-back-bytes", "\(cache=="disk" ? 1 : cap/5)MiB")
    mpv.set("cache-secs", String(policy.forwardSeconds))
  }

  func configureMPV(_ mpv: MPV) {
    mpv.set("sub-speed", String(1 / captionRate))
    adjustDelay("audio-delay", milliseconds: audioDelay)
    adjustDelay("sub-delay", milliseconds: subtitleDelay)
    #if os(macOS)
      OutputPreferences().apply(to: mpv)
    #endif
    if UserDefaults.standard.bool(forKey: "forceSoftwareDecode") { mpv.set("hwdec", "no") }
    configureBuffer(mpv)
    mpv.set("speed", String(actualSpeed))
    mpv.set("aid", audio)
    mpv.set("sid", externalSubtitle(subtitle) || useCaptionOverlay(subtitle) ? "no" : subtitle)
    mpv.set("audio-pitch-correction", "yes")
    mpv.set("pause", paused ? "yes" : "no")
  }
}

extension PlayerModel {
  func negotiate(_ clip: Clip, mode: String, preferences: TrackPreferences) async throws
    -> SessionInfo
  {
    let result: SessionInfo
    do {
      result = try await client.startPreferred(
        clip.id, engine: engine, mode: mode, preferences: preferences)
    } catch {
      guard !Task.isCancelled, !finished, mode == "auto", engine == "apple", let decoder = MPV()
      else { throw error }
      mpv = decoder
      engine = "mpv"
      result = try await client.startPreferred(
        clip.id, engine: engine, mode: "direct", preferences: preferences)
    }

    return result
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
          throughput = max(0, event?.observedBitrate ?? 0)
          mediaBitrate = Self.mediaRate(
            video: event?.averageVideoBitrate ?? 0, audio: event?.averageAudioBitrate ?? 0)
        }
      }
    }
    if item.status == .readyToPlay { ready = true }
    item.preferredForwardBufferDuration = policy.forwardSeconds
  }
}

extension PlayerModel {
  func updateSoftwareOutput(_ mpv: MPV, duration: Double) -> (Double, Bool) {
    let time = mpv.number("time-pos")
    buffer = max(0, mpv.number("demuxer-cache-duration"))
    throughput = max(0, mpv.number("cache-speed") * 8)
    if time >= 0 && image != nil { ready = true }
    let done = mpv.number("eof-reached") == 1 || time >= duration - 0.05
    mpv.set("cache-secs", String(policy.forwardSeconds))
    return (time, done)
  }
}

#if os(macOS)
  extension PlayerModel {
    // Keep the original video samples. Shift only the selected audio track,
    // clipping to the video timeline so end-of-episode detection stays intact.
    static func alignedAsset(_ source: AVAsset, milliseconds: Int) async throws
      -> AVMutableComposition
    {
      let duration = try await source.load(.duration)
      let audio = try await source.loadTracks(withMediaType: .audio)
      guard duration.isNumeric, audio.count == 1, let track = audio.first else {
        throw URLError(.unsupportedURL)
      }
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
      syncTask = Task { [weak self] in
        do {
          try await Task.sleep(for: .milliseconds(220))
          let asset: AVAsset
          if delay == 0 {
            asset = source
          } else {
            asset = try await Self.alignedAsset(source, milliseconds: delay)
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
          if !Task.isCancelled, self?.native.currentItem === original { self?.syncProblem = true }
        }
      }
    }
  }
#endif
