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
  var skips = SkipState()
  var undoPosition: Double?
  var undoExpiry: Task<Void, Never>?
  var skipTask: Task<Void, Never>?
  let native = AVPlayer()
  var mpv: MPV?
  var image: CGImage?
  var renderPixels: CGSize = .zero
  #if os(macOS)
    @ObservationIgnored var miniWindow: NSPanel?
  #endif
  @ObservationIgnored var syncTask: Task<Void, Never>?
  @ObservationIgnored var syncSource: AVURLAsset?
  var syncProblem = false
  var pipCaption = ""
  @ObservationIgnored weak var softwarePip: SoftwarePip?
  var nativeDrops: Int?
  var floating: AVPictureInPictureController?
  var scanDirection = 0
  var engine = "apple"
  var info: SessionInfo?
  var error = ""
  var current = 0.0
  var speed = 1.0
  var temporary = false
  var paused = true
  var buffer = 0.0
  var throughput = 0.0
  var mediaBitrate = 0.0
  var latency = 0.0
  var discAngle: UInt32 = 0
  var audio = "auto"
  var subtitle = "auto"
  private(set) var captionGeneration = 0
  var trackPreferences: TrackPreferences?
  var importedCaptions: SubtitleWindow?
  var captionRate = CaptionSettings.savedRate {
    didSet { mpv?.set("sub-speed", String(1 / captionRate)) }
  }
  var subtitleDelay = 0 {
    didSet { adjustDelay("sub-delay", milliseconds: subtitleDelay) }
  }
  var audioDelay = 0 {
    didSet {
      adjustDelay("audio-delay", milliseconds: audioDelay)
      if audioDelay != oldValue, engine == "apple" { alignNativeAudio() }
    }
  }
  var waiting = false
  var limit = 128
  var cache = "memory"
  var pending = false
  var ended = false
  private(set) var clipID = ""
  private var smartCandidate: Clip?
  var pendingSeek = PendingSeek()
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
  var measured: ContinuousClock.Instant?
  private var lastTime = 0.0
  private(set) var finished = false
  var ready = false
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
    smartCandidate = clip
    let preferences = TrackPreferences(clip, server: client.address)
    trackPreferences = preferences
    skips = SkipState()
    let software = UserDefaults.standard.bool(forKey: "forceSoftwareDecode")
    let localCopy =
      (try? downloads?.lookup(client.address, item: clip.id)).flatMap { downloads?.localFile($0) }
      != nil
    mpv =
      Self.useSystem(clip, mode: localCopy ? "direct" : mode, software: software, local: localCopy)
      ? nil : MPV()
    engine = mpv == nil ? "apple" : "mpv"
    do {
      let start = ContinuousClock.now
      if let local = OfflinePlayback(
        store: downloads, client: client, clip: clip, native: engine == "apple")
      {
        offline = local
        skips.plan = local.copy.offlineSkips(duration: local.session.duration)?.configured(
          episode: clip.episode)
        let result = preferences.apply(
          to: local.session, offline: true, native: engine == "apple",
          forcedAudio: Int(local.session.audio).map {
            $0 > 0 && $0 <= local.session.embeddedAudioCount ? String($0) : "auto"
          } ?? "auto")
        try begin(result, fromStart: fromStart)
        if engine == "apple", Int(audio) != nil { selectLocalAudio(audio) }
        return
      }
      await ProgressJournal.shared.flush(client)
      let result = try await negotiate(clip, mode: mode, preferences: preferences)
      if Task.isCancelled || finished {
        await client.close(result.session)
        return
      }
      applyCachePolicy(result, preload: preload)
      latency = start.duration(to: .now) / .milliseconds(1)
      try begin(result, fromStart: fromStart)
      if reviewAt == nil { fetchSkips(clip, duration: result.duration) }
    } catch { self.error = error.localizedDescription }
  }
}

extension PlayerModel {
  private func begin(_ result: SessionInfo, fromStart: Bool) throws {
    info = result
    speed = trackPreferences?.rate ?? result.speed
    audio = result.audio.isEmpty ? "auto" : result.audio
    subtitle = result.selectedSubtitle()
    current = Self.startPosition(
      result.position, back: UserDefaults.standard.integer(forKey: "resumeBack"),
      fromStart: fromStart)
    if let reviewAt { current = min(result.duration, max(0, reviewAt)) }
    do { try load(result) } catch {
      reportFault(engine == "mpv" ? .software : .native)
      throw error
    }
  }

  private func reportFault(_ fault: PlaybackClient.Fault) {
    guard offline == nil, let session = info?.session, !session.isEmpty else { return }
    Task { [client] in await client.report(fault, session: session) }
  }

  func retryWithSoftware(_ session: SessionInfo) {
    guard engine == "apple", let decoder = MPV() else {
      reportFault(.decoder)
      native.replaceCurrentItem(with: nil)
      error = "系统解码失败，未找到软件解码器"
      return
    }
    closeWindow()
    native.pause()
    native.replaceCurrentItem(with: nil)
    pendingSeek = PendingSeek()
    engine = "mpv"
    mpv = decoder
    decoder.set("hwdec", "no")
    if offline == nil && session.mode != "direct" {
      switchOnlineAudio(audio, recovering: true)
    } else {
      do { try load(session) } catch {
        reportFault(.software)
        self.error = error.localizedDescription
      }
    }
  }

  private func load(_ result: SessionInfo) throws {
    let url = try offline?.file ?? client.mediaURL(result)
    lastMotion = ContinuousClock.now
    ready = false
    #if os(iOS)
      native.audiovisualBackgroundPlaybackPolicy = .continuesIfPossible
      if !UIApplication.shared.isProtectedDataAvailable { paused = true }
      if !paused {
        try AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        try? AVAudioSession.sharedInstance().setSupportsMultichannelContent(true)
      }
    #endif
    if let mpv {
      if !result.externalAudio.isEmpty || info?.externalAudio.isEmpty == false {
        try mpv.audioFiles(offline?.companionAudio ?? result.companionURLs(for: url))
      }
      configureMPV(mpv)
      try mpv.load(url, start: current)
      captionGeneration += 1
      return
    }
    syncTask?.cancel()
    syncSource = nil
    syncProblem = false
    let item = AVPlayerItem(url: url)
    item.appliesPerFrameHDRDisplayMetadata = true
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
    if audioDelay != 0 { alignNativeAudio() }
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
    if !fromMarker {
      undoPosition = nil
      skips.userSeek(value)
    }
    move(to: value, interactive: !fromMarker)
  }

  private func move(to value: Double, interactive: Bool = false) {
    guard let info else { return }
    endPreload()
    ended = false
    current = max(0, min(info.duration, value))
    lastMotion = ContinuousClock.now
    if let mpv {
      mpv.seek(current)
      return
    }
    seekNative(info, interactive: interactive)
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
    req.watched = ended || current / info.duration * 100 >= Double(percent == 0 ? 90 : percent)
    if req.watched, let candidate = smartCandidate {
      smartCandidate = nil
      downloads?.scheduleNext(candidate, server: client.address)
    }
    offline?.checkpoint(&req)
    ProgressJournal.shared.record(req, for: client.address)
    lastSample = ContinuousClock.now
    Task { [sample = playbackSample(req)] in
      await ProgressJournal.shared.flush(client, sample: sample)
      pending = !ProgressJournal.shared.pending(client.address).isEmpty
    }
  }

  func close() {
    guard !finished else { return }
    finished = true
    syncTask?.cancel()
    audioTask?.cancel()
    skipTask?.cancel()
    endPreload()
    pause(true)
    closeWindow()
    native.replaceCurrentItem(with: nil)
    mpv = nil
    image = nil
    if let offline {
      offline.finish()
    } else if let info {
      Task { await client.close(info.session) }
    }
  }

  func tick(now: ContinuousClock.Instant = .now) {
    guard let info, !finished, error.isEmpty else { return }
    let delta = lastUpdate.duration(to: now) / .seconds(1)
    guard delta >= 0.2 else { return }
    lastUpdate = now
    var time = native.currentTime().seconds
    var done = false
    if let item = native.currentItem {
      if item.status == .failed {
        reportFault(.native)
        retryWithSoftware(info)
        return
      }
      updateNative(item, time: time, now: now)
      done = ready && time >= info.duration - 0.08
    }
    if let mpv {
      let code = mpv.takeFailure()
      if code < 0 {
        let fault: PlaybackClient.Fault =
          switch code {
          case -13: .loading
          case -14: .audioOutput
          case -15: .videoOutput
          case -16, -17, -18: .format
          default: .software
          }
        reportFault(fault)
      }
      (time, done) = updateSoftwareOutput(mpv, duration: info.duration)
    }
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
    if waiting && !switchingAudio && stalled > .seconds(7),
      lastRetry.map({ $0.duration(to: now) > .seconds(5) }) ?? true
    {
      guard retries.begin() else {
        reportFault(.stall)
        error = "播放中断，请检查网络连接后重试。"
        pause(true)
        return
      }
      let renew = lastRetry != nil && offline == nil && info.discTitle.isEmpty
      lastRetry = now
      if renew {
        // A NAS restart invalidates session URLs. Retain position and selected tracks.
        switchOnlineAudio(audio)
        return
      }
      do { try load(info) } catch { self.error = error.localizedDescription }
    }
  }

  func switchOnlineAudio(
    _ value: String, angle: UInt32? = nil, title: String? = nil, recovering: Bool = false
  ) {
    let selected = UInt32(value) ?? 1
    guard selected > 0, let old = info else { return }
    switchingAudio = true
    audioTask = Task {
      defer { switchingAudio = false }
      do {
        let next = try await client.start(
          clipID, engine: engine, audio: engine == "mpv" ? 0 : selected - 1,
          angle: angle ?? discAngle, title: title ?? old.discTitle)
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
        let previous = (current, audio, subtitle)
        if title != nil {
          sample()
          pendingSeek = PendingSeek()
          current = next.position
          audio = "auto"
          subtitle = next.selectedSubtitle()
        }
        do { try load(next) } catch {
          (current, audio, subtitle) = previous
          await client.close(next.session)
          throw error
        }
        if let angle { discAngle = angle }
        if title != nil { resetTitle() }
        sequence = 0
        elapsed = 0
        info = next
        audio = value
        native.isMuted = value == "no"
        await client.close(old.session)
      } catch {
        trackError = "播放切换失败：" + error.localizedDescription
        if recovering { self.error = trackError }
      }
    }
  }

  func reload() {
    guard let info else { return }
    buffer = 0
    throughput = 0
    mediaBitrate = 0
    retries = PlaybackRetries()
    error = ""
    do { try load(info) } catch { self.error = error.localizedDescription }
  }
}
