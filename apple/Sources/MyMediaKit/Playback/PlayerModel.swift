import AVFoundation
import AVKit
import Foundation
import MediaPlayerCore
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
  var matroska: MatroskaPlayer?
  let matroskaWindow = MatroskaPictureInPicture()
  var nativeDrops: Int?
  var floating: AVPictureInPictureController?
  var scanDirection = 0
  var engine = "apple"
  var info: SessionInfo?
  var error = ""
  var current = 0.0
  var speed = 1.0
  var temporary = false
  var boostRate: Double?
  var boostCopy: BoostCopy?
  var feedback = PlaybackFeedback()
  var restoreCaptionAt: Double?
  var previousCaption: String?
  var jumpOrigin: Double?
  var paused = true
  var buffer = 0.0
  var hlsBuffer: HLSBuffer?
  var directBuffer: DirectBuffer?
  var bypassDirectBuffer = false
  var throughput = 0.0
  var mediaBitrate = 0.0
  var latency = 0.0
  var discAngle: UInt32 = 0
  var audio = "auto"
  var subtitle = "auto"
  private(set) var captionGeneration = 0
  var trackPreferences: TrackPreferences?
  var importedCaptions: SubtitleWindow?
  var captionRate = 1.0
  var subtitleDelay = 0
  var waiting = false
  var limit = 128
  var cache = "memory"
  var pending = false
  var ended = false
  @ObservationIgnored var endTask: Task<Void, Never>?
  private(set) var clipID = ""
  private var smartCandidate: Clip?
  @ObservationIgnored private var checkpoint = ResumeCheckpoint()
  private var libraryID = ""
  var pendingSeek = PendingSeek()
  var audioTask: Task<Void, Never>?
  var switchingAudio = false
  var trackError = ""
  private var sequence: UInt32 = 0
  private var elapsed = 0.0
  // Wall time can jump during offline playback. Keep sampling and stall
  // detection on one monotonic timeline, independent of server timestamps.
  private var lastSample = ContinuousClock.now
  private var lastUpdate = ContinuousClock.now
  var recovery = StallRecovery()
  var measured: ContinuousClock.Instant?
  private var lastTime = 0.0
  private(set) var finished = false
  var ready = false
  var warmTask: Task<Void, Never>?
  var nextID = ""
  var warm: PlayerModel?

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
    libraryID = clip.libraryID
    smartCandidate = clip
    let preferences = TrackPreferences(clip, server: client.address)
    trackPreferences = preferences
    undoExpiry?.cancel()
    undoPosition = nil
    skips = SkipState()
    skips.scope = preferences.scope
    do {
      let start = ContinuousClock.now
      if !preload { await downloads?.refreshCopy(client.address, item: clip.id) }
      guard !Task.isCancelled, !finished else { return }
      if let local = OfflinePlayback(
        store: downloads, client: client, clip: clip, native: engine == "apple")
      {
        offline = local
        skips.plan = local.copy.offlineSkips(duration: local.session.duration)
        let result = preferences.apply(
          to: local.session, offline: true, native: engine == "apple",
          forcedAudio: Int(local.session.audio).map {
            $0 > 0 && $0 <= local.session.embeddedAudioCount ? String($0) : "auto"
          } ?? "auto")
        try begin(result, fromStart: fromStart)
        if engine == "apple", Int(audio) != nil { selectLocalAudio(audio) }
        return
      }
      #if os(iOS)
        let opening = PlaybackOpeningTask()
        defer { opening.finish() }
      #endif
      await ProgressJournal.shared.flush(client)
      let result = try await onlineSession(
        clip, mode: mode, preferences: preferences, preload: preload)
      applyCachePolicy(result, preload: preload)
      hlsBuffer = await makeHLSBuffer(result, preload: preload)
      if Task.isCancelled || finished {
        stopHLSBuffer()
        stopMatroska()
        await client.close(result.session)
        return
      }
      latency = start.duration(to: .now) / .milliseconds(1)
      try begin(result, fromStart: fromStart)
      if reviewAt == nil { fetchSkips(clip, duration: result.duration) }
    } catch { self.error = MediaIdentity.errorMessage(error) }
  }
}

extension PlayerModel {
  private func begin(_ result: SessionInfo, fromStart: Bool) throws {
    info = result
    speed = trackPreferences?.rate ?? result.speed
    audio = result.audio.isEmpty ? "auto" : result.audio
    subtitle = result.selectedSubtitle()
    current = checkpoint.start(
      at: result.position, back: UserDefaults.standard.object(forKey: "resumeBack") as? Int ?? 5,
      fromStart: fromStart)
    if let reviewAt { current = min(result.duration, max(0, reviewAt)) }
    do { try load(result) } catch {
      reportFault(.native)
      throw error
    }
  }

  func pause(_ value: Bool, remote: Bool = false) {
    #if os(iOS)
      if !value && !canResumePhonePlayback(remote: remote) { return }
    #endif
    if !value && ended { seek(0) }
    if value {
      hlsBuffer?.suspend()
      directBuffer?.suspend()
    }
    paused = value
    recovery.motion()
    if value {
      clearBoost()
      sample()
    }
    updatePauseOutput()
  }

  func seek(_ value: Double, fromMarker: Bool = false) {
    jumpOrigin = nil
    recovery.resetBudget()
    undoExpiry?.cancel()
    undoPosition = nil
    if !fromMarker { skips.userSeek(value) }
    if let info { checkpoint.seek(to: max(0, min(info.duration, value))) }
    move(to: value, interactive: !fromMarker, skipOrigin: fromMarker ? current : nil)
  }

  func move(to value: Double, interactive: Bool = false, skipOrigin: Double? = nil) {
    guard let info else { return }
    endPreload()
    ended = false
    if let item = native.currentItem { watchEnd(of: item) }
    hlsBuffer?.suspend()
    directBuffer?.suspend()
    current = max(0, min(info.duration, value))
    recovery.motion()
    if let matroska {
      let generation = pendingSeek.begin(current, skipOrigin: skipOrigin)
      matroska.seek(to: current)
      pendingSeek.complete(generation, succeeded: true)
      ready = false
      updateMatroska()
    } else {
      seekNative(info, interactive: interactive, skipOrigin: skipOrigin)
    }
  }

  private func sample() {
    guard reviewAt == nil, let info, ready || (finished && checkpoint.explicitlySought) else {
      return
    }
    sequence += 1
    var req = WatchRequest()
    req.action = "progress"
    req.session = info.session
    checkpoint.advance(to: current)
    req.position = min(info.duration, checkpoint.position)
    req.sequence = sequence
    req.speed = speed
    req.elapsed = elapsed
    req.audio = info.savedAudio(audio)
    if importedCaptions == nil { req.subtitle = restoreCaptionAt == nil ? subtitle : "no" }
    let percent = UserDefaults.standard.integer(forKey: "completePercent")
    req.watched = ended || req.position / info.duration * 100 >= Double(percent == 0 ? 90 : percent)
    if req.watched, let candidate = smartCandidate {
      smartCandidate = nil
      downloads?.scheduleNext(candidate, server: client.address)
    }
    offline?.checkpoint(&req)
    ProgressJournal.shared.record(
      req, for: client.address, closingLibrary: finished ? libraryID : nil)
    lastSample = ContinuousClock.now
    Task { [sample = playbackSample(req)] in
      await ProgressJournal.shared.flush(client, sample: sample)
      pending = !ProgressJournal.shared.pending(client.address).isEmpty
    }
  }

  func close() {
    guard !finished else { return }
    finished = true
    discardBoostCopy()
    feedback.task?.cancel()
    endTask?.cancel()
    directBuffer?.stop()
    directBuffer = nil
    stopHLSBuffer()
    audioTask?.cancel()
    skipTask?.cancel()
    endPreload()
    pause(true)
    stopMatroska()
    stopPictureInPicture()
    native.replaceCurrentItem(with: nil)
    if let offline {
      offline.finish()
    } else if let info {
      Task { await client.close(info.session) }
    }
  }

  func tick(now: ContinuousClock.Instant = .now) {
    guard info != nil, !finished, error.isEmpty else { return }
    let delta = lastUpdate.duration(to: now) / .seconds(1)
    guard delta >= 0.2 else { return }
    lastUpdate = now
    let time = matroska?.current ?? native.currentTime().seconds
    guard let done = updateOutput(time: time, now: now) else { return }
    if pendingSeek.destination != nil {
      guard ready, acceptSeek(at: time) else {
        checkStall(now)
        return
      }
      recovery.motion(at: now)
    }
    updatePosition(time, delta: delta, now: now)
    restoreRewindCaption()
    if !paused, let target = playbackTarget(ready: ready, done: done) {
      seek(target, fromMarker: true)
      return
    }
    if !paused && done {
      finishPlayback()
      return
    }
    checkStall(now)
    if !paused && lastSample.duration(to: now) > .seconds(3) { sample() }
  }
  private func updatePosition(_ time: Double, delta: Double, now: ContinuousClock.Instant) {
    if ready && time.isFinite && time >= 0 {
      if abs(lastTime - time) > 0.005 {
        if !paused { elapsed += min(0.5, delta) }
        recovery.motion(at: now, position: paused ? nil : time)
      }
      if !paused || abs(current - time) > 0.005 { current = time }
      checkpoint.advance(to: time)
      lastTime = time
    }
  }
  private func checkStall(_ now: ContinuousClock.Instant) {
    guard let info else { return }
    let source: StallRecovery.Source =
      matroska != nil || directBuffer != nil || boostCopy?.active == true
      ? .buffered : (offline == nil && info.discTitle.isEmpty ? .online : .localOrDisc)
    let action = recovery.evaluate(
      at: now, paused: paused, switchingAudio: switchingAudio, source: source)
    waiting = action != .playing
    switch action {
    case .playing, .waiting:
      return
    case .failed:
      reportFault(.stall)
      error = "播放中断，请检查网络连接后重试。"
      pause(true)
    case .bypassBuffer:
      if matroska != nil {
        returnToSystemPlayer()
        return
      }
      if recoverBoostCopy() { return }
      bypassDirectBuffer = true
      reportFault(.buffer)
      reload()
    case .renew:
      // A NAS restart invalidates session URLs. Retain position and selected tracks.
      switchOnlineAudio(audio)
    case .reload:
      do { try load(info) } catch { self.error = MediaIdentity.errorMessage(error) }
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
          clipID, engine: engine, mode: "auto", audio: selected - 1,
          angle: angle ?? discAngle, title: title ?? old.discTitle)
        let replacement = try await prepareReplacement(next, replacing: old, audio: value)
        let previous = (current, audio, subtitle)
        if title != nil {
          sample()
          pendingSeek.invalidate()
          current = next.position
          audio = "auto"
          subtitle = next.selectedSubtitle()
        }
        let previousBuffer = hlsBuffer
        hlsBuffer = replacement
        applyCachePolicy(next, preload: false)
        do { try load(next) } catch {
          replacement?.stop()
          hlsBuffer = previousBuffer
          applyCachePolicy(old, preload: false)
          (current, audio, subtitle) = previous
          await client.close(next.session)
          throw error
        }
        previousBuffer?.stop()
        discardBoostCopy()
        if let angle { discAngle = angle }
        if title != nil {
          checkpoint.seek(to: current)
          resetTitle()
        }
        sequence = 0
        elapsed = 0
        info = next
        audio = value
        if !recovering { native.isMuted = value == "no" }
        await client.close(old.session)
      } catch {
        guard !Task.isCancelled, !finished else { return }
        trackError = "播放切换失败：" + MediaIdentity.errorMessage(error)
        if recovering { failRecovery() }
      }
    }
  }

}
