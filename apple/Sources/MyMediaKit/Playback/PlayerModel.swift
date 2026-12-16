import AVFoundation
import AVKit
import Foundation
import Observation
import SwiftUI

@MainActor @Observable
final class PlayerModel {
  let client: PlaybackClient
  let downloads: DownloadStore?
  var reviewAt: Double?
  var offline: OfflinePlayback?
  let marks = BookmarkStore()
  var loop = SegmentLoop()
  var skips = SkipState()
  var skipTask: Task<Void, Never>?
  let native = AVPlayer()
  #if os(macOS)
    var floating: NSPanel?
    var mpv: MPV?
    var image: CGImage?
  #else
    var floating: AVPictureInPictureController?
  #endif
  var engine = "apple"
  var info: SessionInfo?
  var error = ""
  var current = 0.0
  var speed = 1.0
  var temporary = false
  var paused = true
  var buffer = 0.0
  var throughput = 0.0
  var latency = 0.0
  var discAngle: UInt32 = 0
  var audio = "auto"
  var subtitle = "auto"
  private(set) var captionGeneration = 0
  var trackPreferences: TrackPreferences?
  var importedCaptions: SubtitleWindow?
  var captionRate = 1.0 {
    didSet {
      #if os(macOS)
        mpv?.set("sub-speed", String(1 / captionRate))
      #endif
    }
  }
  var subtitleDelay = 0 {
    didSet { adjustDelay("sub-delay", milliseconds: subtitleDelay) }
  }
  var audioDelay = 0 {
    didSet { adjustDelay("audio-delay", milliseconds: audioDelay) }
  }
  var waiting = false
  var limit = 128
  var cache = "memory"
  var pending = false
  var ended = false
  private var clipID = ""
  private var pendingSeek = PendingSeek()
  var primingSeek: Bool { pendingSeek.priming }
  var audioTask: Task<Void, Never>?
  var switchingAudio = false
  var trackError = ""
  private var sequence: UInt32 = 0
  private var elapsed = 0.0
  // Wall time can jump during offline playback. Keep sampling and stall
  // detection on one monotonic timeline, independent of server timestamps.
  private var lastSample = ContinuousClock.now
  private var lastUpdate = ContinuousClock.now
  private var lastMotion = ContinuousClock.now
  private var lastRetry: ContinuousClock.Instant?
  private var retries = PlaybackRetries()
  private var measured: ContinuousClock.Instant?
  private var lastTime = 0.0
  private var finished = false
  private var ready = false
  var warmTask: Task<Void, Never>?
  var nextID = ""
  var warm: PlayerModel?
  var cap: Int { max(16, limit) }

  init(client: PlaybackClient, downloads: DownloadStore? = DownloadStore.shared) {
    self.client = client
    self.downloads = downloads
  }

  func open(_ clip: Clip, mode: String = "auto", preload: Bool = false, fromStart: Bool = false)
    async
  {
    error = ""
    paused = preload
    discAngle = 0
    clipID = clip.id
    let preferences = TrackPreferences(clip, server: client.address)
    trackPreferences = preferences
    #if os(macOS)
      mpv = MPV()
      if mpv != nil { engine = "mpv" }
    #endif
    do {
      let start = ContinuousClock.now
      if let local = OfflinePlayback(
        store: downloads, client: client, clip: clip, native: engine == "apple")
      {
        offline = local
        skips.plan = local.copy.offlineSkips(duration: local.session.duration)
        let result = preferences.apply(to: local.session, offline: true, native: engine == "apple")
        try begin(result, fromStart: fromStart)
        if engine == "apple", Int(audio) != nil { selectLocalAudio(audio) }
        return
      }
      await ProgressJournal.shared.flush(client)
      let result = try await client.startPreferred(
        clip.id, engine: engine, mode: mode, preferences: preferences)
      if Task.isCancelled || finished {
        await client.close(result.session)
        return
      }
      latency = start.duration(to: .now) / .milliseconds(1)
      try begin(result, fromStart: fromStart)
      if reviewAt == nil { fetchSkips(clip, duration: result.duration) }
    } catch { self.error = error.localizedDescription }
  }

  private func begin(_ result: SessionInfo, fromStart: Bool) throws {
    info = result
    speed = result.speed
    audio = result.audio.isEmpty ? "auto" : result.audio
    subtitle = result.selectedSubtitle()
    current = Self.startPosition(
      result.position, back: UserDefaults.standard.integer(forKey: "resumeBack"),
      fromStart: fromStart)
    if let reviewAt { current = min(result.duration, max(0, reviewAt)) }
    try load(result)
  }

  private func load(_ result: SessionInfo) throws {
    let url = try offline?.file ?? client.mediaURL(result)
    lastMotion = ContinuousClock.now
    ready = false
    #if os(macOS)
      if let mpv {
        if !result.externalAudio.isEmpty || info?.externalAudio.isEmpty == false {
          try mpv.audioFiles(offline == nil ? result.companionURLs(for: url) : [])
        }
        configureMPV(mpv)
        try mpv.load(url, start: current)
        captionGeneration += 1
        return
      }
    #endif
    #if os(iOS)
      native.audiovisualBackgroundPlaybackPolicy = .continuesIfPossible
      if !UIApplication.shared.isProtectedDataAvailable { paused = true }
      if !paused {
        try AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        try? AVAudioSession.sharedInstance().setSupportsMultichannelContent(true)
      }
    #endif
    let item = AVPlayerItem(url: url)
    item.audioTimePitchAlgorithm = .spectral
    item.preferredForwardBufferDuration = policy.forwardSeconds
    native.replaceCurrentItem(with: item)
    if let target = pendingSeek.destination {
      move(to: target)
    } else if current > 0 {
      move(to: current)
    }
    native.isMuted = audio == "no" || native.isMuted
    native.rate = effectiveRate
  }

  func pause(_ value: Bool) {
    #if os(iOS)
      if !value && !UIApplication.shared.isProtectedDataAvailable { return }
    #endif
    if !value && ended { seek(0) }
    paused = value
    lastMotion = ContinuousClock.now
    if value {
      temporary = false
      sample()
    }
    updatePauseOutput()
  }

  func seek(_ value: Double, fromMarker: Bool = false) {
    retries = PlaybackRetries()
    if !fromMarker { skips.userSeek(value) }
    move(to: value, interactive: !fromMarker)
  }

  private func move(to value: Double, interactive: Bool = false) {
    guard let info else { return }
    endPreload()
    ended = false
    current = max(0, min(info.duration, value))
    lastMotion = ContinuousClock.now
    #if os(macOS)
      if let mpv {
        mpv.seek(current)
        return
      }
    #endif
    guard let item = native.currentItem else { return }
    let target = CMTime(seconds: current, preferredTimescale: 600)
    let prime =
      interactive && offline == nil && item.status == .readyToPlay && current > 0
      && PendingSeek.shouldPrime(
        bitrate: info.bitrate, direct: info.mode == "direct",
        buffered: item.loadedTimeRanges.contains { $0.timeRangeValue.containsTime(target) })
    let generation = pendingSeek.begin(current, prime: prime)
    item.cancelPendingSeeks()
    guard prime else {
      finishSeek(target, generation: generation)
      return
    }

    // Start a contiguous read at the preceding sync sample, then seek
    // exactly. The preliminary frame must never be recorded as progress.
    native.pause()
    let tolerance = CMTime(seconds: 2, preferredTimescale: 600)
    native.seek(to: target, toleranceBefore: tolerance, toleranceAfter: .zero) {
      [weak self, weak item] completed in
      Task { @MainActor in
        guard let item else { return }
        if completed {
          let deadline = ContinuousClock.now + .milliseconds(180)
          while ContinuousClock.now < deadline {
            guard self?.pendingSeek.isCurrent(generation) == true else { return }
            if item.loadedTimeRanges.contains(where: { $0.timeRangeValue.containsTime(target) }) {
              break
            }
            try? await Task.sleep(for: .milliseconds(10))
          }
        }
        guard let self, !self.finished, self.native.currentItem === item,
          self.pendingSeek.isCurrent(generation)
        else { return }
        self.finishSeek(target, generation: generation)
      }
    }
  }

  private func finishSeek(_ target: CMTime, generation: Int) {
    self.native.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero) {
      [weak self] completed in
      Task { @MainActor in
        guard let self, !self.finished, self.pendingSeek.isCurrent(generation) else { return }
        let restoreRate = self.primingSeek
        self.pendingSeek.complete(generation, succeeded: completed)
        if restoreRate { self.native.rate = self.effectiveRate }
      }
    }
  }

  private func sample() {
    guard reviewAt == nil, let info, ready else { return }
    sequence += 1
    var req = WatchRequest()
    req.action = "progress"
    req.session = info.session
    req.position = current
    req.sequence = sequence
    req.speed = speed
    req.elapsed = elapsed
    req.audio = info.savedAudio(audio)
    if importedCaptions == nil { req.subtitle = subtitle }
    let percent = UserDefaults.standard.integer(forKey: "completePercent")
    req.watched = ended || current / info.duration * 100 >= Double(percent == 0 ? 95 : percent)
    offline?.checkpoint(&req)
    ProgressJournal.shared.record(req, for: client.address)
    lastSample = ContinuousClock.now
    Task {
      await ProgressJournal.shared.flush(client)
      pending = !ProgressJournal.shared.pending(client.address).isEmpty
    }
  }

  func close() {
    guard !finished else { return }
    finished = true
    audioTask?.cancel()
    skipTask?.cancel()
    endPreload()
    pause(true)
    closeWindow()
    native.replaceCurrentItem(with: nil)
    #if os(macOS)
      mpv = nil
      image = nil
    #endif
    if let offline {
      offline.finish()
    } else if let info {
      Task { await client.close(info.session) }
    }
  }
}

extension PlayerModel {
  private func updateNative(_ item: AVPlayerItem, time: Double, now: ContinuousClock.Instant) {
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
          throughput = max(0, log?.events.last?.observedBitrate ?? 0)
        }
      }
    }
    if item.status == .readyToPlay { ready = true }
    item.preferredForwardBufferDuration = policy.forwardSeconds
  }
  func tick(now: ContinuousClock.Instant = .now) {
    guard let info, !finished, error.isEmpty else { return }
    let delta = lastUpdate.duration(to: now) / .seconds(1)
    guard delta >= 0.2 else { return }
    lastUpdate = now
    var time = native.currentTime().seconds
    var done = false
    if let item = native.currentItem {
      updateNative(item, time: time, now: now)
      done = ready && time >= info.duration - 0.08
    }
    #if os(macOS)
      if let mpv {
        time = mpv.number("time-pos")
        buffer = max(0, mpv.number("demuxer-cache-duration"))
        throughput = max(0, mpv.number("cache-speed") * 8)
        if time >= 0 && image != nil { ready = true }
        done = mpv.number("eof-reached") == 1 || time >= info.duration - 0.05
        mpv.set("cache-secs", String(policy.forwardSeconds))
      }
    #endif
    if pendingSeek.destination != nil {
      guard ready, pendingSeek.accept(time) else {
        checkStall(now)
        return
      }
      lastMotion = now
    }
    updatePosition(time, delta: delta, now: now)
    if !paused, let target = playbackTarget(ready: ready, done: done) {
      move(to: target)
      return
    }
    if !paused && done {
      ended = true
      pause(true)
      return
    }
    checkStall(now)
    if !paused && lastSample.duration(to: now) > .seconds(3) { sample() }
  }
  private func updatePosition(_ time: Double, delta: Double, now: ContinuousClock.Instant) {
    if ready && time.isFinite && time >= 0 {
      if abs(lastTime - time) > 0.005 {
        if !paused { elapsed += min(0.5, delta) }
        lastMotion = now
        if !paused { retries.observe(time) }
      }
      if !paused || abs(current - time) > 0.005 { current = time }
      lastTime = time
    }
  }
  private func checkStall(_ now: ContinuousClock.Instant) {
    guard let info else { return }
    let stalled = lastMotion.duration(to: now)
    waiting = !paused && stalled > .milliseconds(1500)
    if waiting && stalled > .seconds(7),
      lastRetry.map({ $0.duration(to: now) > .seconds(5) }) ?? true
    {
      guard retries.begin() else {
        error = "播放中断，请检查局域网或尝试其他播放方式。"
        pause(true)
        return
      }
      lastRetry = now
      do { try load(info) } catch { self.error = error.localizedDescription }
    }
  }

  var hasClip: Bool { !clipID.isEmpty }

  func switchOnlineAudio(_ value: String, angle: UInt32? = nil) {
    let selected = UInt32(value) ?? 1
    guard selected > 0, let old = info else { return }
    switchingAudio = true
    audioTask = Task {
      defer { switchingAudio = false }
      do {
        let next = try await client.start(
          clipID, engine: engine, audio: engine == "mpv" ? 0 : selected - 1,
          angle: angle ?? discAngle)
        guard !Task.isCancelled, !finished else {
          await client.close(next.session)
          return
        }
        if let index = old.externalIndex(value),
          !next.externalAudio.indices.contains(index)
            || next.externalAudio[index] != old.externalAudio[index]
        {
          await client.close(next.session)
          throw URLError(.resourceUnavailable)
        }
        do { try load(next) } catch {
          await client.close(next.session)
          throw error
        }
        if let angle { discAngle = angle }
        sequence = 0
        elapsed = 0
        info = next
        audio = value
        native.isMuted = value == "no"
        await client.close(old.session)
      } catch {
        trackError = (angle == nil ? "音轨切换失败：" : "角度切换失败：") + error.localizedDescription
      }
    }
  }

  func reload() {
    guard let info else { return }
    buffer = 0
    throughput = 0
    retries = PlaybackRetries()
    error = ""
    do { try load(info) } catch { self.error = error.localizedDescription }
  }
}
