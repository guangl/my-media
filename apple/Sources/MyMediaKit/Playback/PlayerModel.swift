import AVFoundation
import AVKit
import Foundation
import Observation
import SwiftUI

@MainActor @Observable
final class PlayerModel {
  let client: PlaybackClient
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
  var audio = "auto"
  var subtitle = "auto"
  var waiting = false
  var limit = 128
  var cache = "memory"
  var actualSpeed: Double { temporary ? 2 : speed }
  var policy: BufferPolicy {
    BufferPolicy(
      limitMiB: limit, speed: actualSpeed, bitrate: info?.bitrate ?? 0, throughput: throughput)
  }
  var pending = false
  var ended = false
  private var clipID = ""
  private var pendingSeek = PendingSeek()
  private var audioTask: Task<Void, Never>?
  var switchingAudio = false
  var trackError = ""
  private var sequence: UInt32 = 0
  private var elapsed = 0.0
  private var lastSample = Date()
  private var lastUpdate = Date()
  private var lastMotion = Date()
  private var lastRetry = Date.distantPast
  private var retryCount = 0
  private var measured = Date.distantPast
  private var lastTime = 0.0
  private var finished = false
  private var ready = false
  private var warmTask: Task<Void, Never>?
  private var nextID = ""
  private var warm: PlayerModel?
  private var cap: Int { max(16, limit) }
  private var effectiveRate: Float { paused ? 0 : Float(actualSpeed) }

  init(client: PlaybackClient) { self.client = client }

  func open(_ clip: Clip, mode: String = "auto", preload: Bool = false) async {
    error = ""
    paused = preload
    clipID = clip.id
    #if os(macOS)
      mpv = MPV()
      if mpv != nil { engine = "mpv" }
    #endif
    do {
      await ProgressJournal.shared.flush(client)
      let start = Date()
      var result = try await client.start(clip.id, engine: engine, mode: mode)
      if engine == "apple", let selected = UInt32(result.audio), selected > 1,
        selected <= result.tracks.filter({ $0.hasPrefix("audio") }).count
      {
        let previous = result.session
        result = try await client.start(clip.id, engine: engine, audio: selected - 1)
        await client.close(previous)
      }
      if Task.isCancelled || finished {
        await client.close(result.session)
        return
      }
      latency = Date().timeIntervalSince(start) * 1000
      info = result
      speed = result.speed
      audio = result.audio.isEmpty ? "auto" : result.audio
      subtitle = result.subtitle.isEmpty ? "auto" : result.subtitle
      current = max(
        0, result.position - Double(UserDefaults.standard.integer(forKey: "resumeBack")))
      try load(result)
    } catch { self.error = error.localizedDescription }
  }

  private func load(_ result: SessionInfo) throws {
    let url = try client.mediaURL(result)
    lastMotion = Date()
    ready = false
    #if os(macOS)
      if let mpv {
        mpv.set("demuxer-cache-dir", URL.cachesDirectory.path)
        mpv.set("demuxer-cache-unlink-files", "immediate")
        mpv.set("cache-on-disk", cache == "memory" ? "no" : "yes")
        mpv.set("demuxer-max-bytes", "\(cap*8/10)MiB")
        mpv.set("demuxer-max-back-bytes", "\(cache=="disk" ? 1 : cap/5)MiB")
        mpv.set("cache-secs", String(policy.forwardSeconds))
        mpv.set("speed", String(actualSpeed))
        mpv.set("aid", audio)
        mpv.set("sid", subtitle)
        mpv.set("pause", paused ? "yes" : "no")
        try mpv.load(url, start: current)
        return
      }
    #endif
    #if os(iOS)
      if !paused {
        try AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
      }
    #endif
    let item = AVPlayerItem(url: url)
    item.preferredForwardBufferDuration = policy.forwardSeconds
    native.replaceCurrentItem(with: item)
    if let target = pendingSeek.destination { seek(target) } else if current > 0 { seek(current) }
    native.isMuted = audio == "no" || native.isMuted
    native.rate = effectiveRate
  }

  func setRate(_ value: Double, boost: Bool = false) {
    temporary = boost
    if !boost { speed = min(2, max(0.5, value)) }
    #if os(macOS)
      if let mpv {
        mpv.set("speed", String(actualSpeed))
        return
      }
    #endif
    native.rate = effectiveRate
  }

  func pause(_ value: Bool) {
    if !value && ended { seek(0) }
    paused = value
    lastMotion = Date()
    if value {
      temporary = false
      sample()
    }
    #if os(macOS)
      if let mpv {
        mpv.set("pause", value ? "yes" : "no")
        mpv.set("speed", String(actualSpeed))
        return
      }
    #endif
    native.rate = effectiveRate
  }

  func seek(_ value: Double) {
    guard let info else { return }
    endPreload()
    ended = false
    current = max(0, min(info.duration, value))
    lastMotion = Date()
    #if os(macOS)
      if let mpv {
        mpv.seek(current)
        return
      }
    #endif
    let generation = pendingSeek.begin(current)
    native.currentItem?.cancelPendingSeeks()
    native.seek(
      to: CMTime(seconds: current, preferredTimescale: 600), toleranceBefore: .zero,
      toleranceAfter: .zero
    ) { [weak self] completed in
      Task { @MainActor in
        self?.pendingSeek.complete(generation, succeeded: completed)
      }
    }
  }

  func step(_ direction: Int) {
    pause(true)
    #if os(macOS)
      if let mpv {
        mpv.step(direction)
        return
      }
    #endif
    if let item = native.currentItem, direction > 0 ? item.canStepForward : item.canStepBackward {
      item.step(byCount: direction)
    } else {
      seek(current + Double(direction) / (info?.fps ?? 24))
    }
  }

  private func sample() {
    guard let info, ready else { return }
    sequence += 1
    var req = WatchRequest()
    req.action = "progress"
    req.session = info.session
    req.position = current
    req.sequence = sequence
    req.speed = speed
    req.elapsed = elapsed
    req.audio = audio
    req.subtitle = subtitle
    let percent = UserDefaults.standard.integer(forKey: "completePercent")
    req.watched = ended || current / info.duration * 100 >= Double(percent == 0 ? 95 : percent)
    ProgressJournal.shared.record(req, for: client.address)
    lastSample = Date()
    Task {
      await ProgressJournal.shared.flush(client)
      pending = !ProgressJournal.shared.pending(client.address).isEmpty
    }
  }

  func close() {
    guard !finished else { return }
    finished = true
    audioTask?.cancel()
    endPreload()
    pause(true)
    closeWindow()
    native.replaceCurrentItem(with: nil)
    #if os(macOS)
      mpv = nil
      image = nil
    #endif
    if let info { Task { await client.close(info.session) } }
  }

  func endPreload() {
    warmTask?.cancel()
    warmTask = nil
    warm?.close()
    warm = nil
    nextID = ""
  }
  func take(_ id: String) -> PlayerModel? {
    guard id == nextID, let warm, warm.error.isEmpty, warm.info != nil else { return nil }
    self.warm = nil
    nextID = ""
    warm.pause(false)
    return warm
  }
  func prefetch(_ clip: Clip?) {
    guard !paused, let clip, let info else { return }
    guard policy.canPreload(remaining: info.duration - current, buffer: buffer), !waiting else {
      if waiting || buffer < 1 && info.duration - current > 2 { endPreload() }
      return
    }
    guard warmTask == nil else { return }
    let next = PlayerModel(client: client)
    next.limit = min(32, cap)
    nextID = clip.id
    warm = next
    warmTask = Task { await next.open(clip, preload: true) }
  }
}

extension PlayerModel {
  func draw() {
    #if os(macOS)
      if let frame = mpv?.frame() { image = frame }
    #endif
  }
  private func updateNative(_ item: AVPlayerItem, time: Double, now: Date) {
    if let range = item.loadedTimeRanges.first(where: {
      $0.timeRangeValue.containsTime(item.currentTime())
    }) {
      buffer = max(0, range.timeRangeValue.end.seconds - time)
    } else {
      buffer = 0
    }
    if now.timeIntervalSince(measured) > 1 {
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
  func tick() {
    guard let info, !finished, error.isEmpty else { return }
    let now = Date()
    let delta = now.timeIntervalSince(lastUpdate)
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
      retryCount = 0
    }
    updatePosition(time, delta: delta, now: now)
    if !paused && done {
      ended = true
      pause(true)
      return
    }
    checkStall(now)
    if !paused && now.timeIntervalSince(lastSample) > 3 { sample() }
  }
  private func updatePosition(_ time: Double, delta: Double, now: Date) {
    if ready && time.isFinite && time >= 0 {
      if abs(lastTime - time) > 0.005 {
        if !paused { elapsed += min(0.5, delta) }
        lastMotion = now
        retryCount = 0
      }
      if !paused || abs(current - time) > 0.005 { current = time }
      lastTime = time
    }
  }
  private func checkStall(_ now: Date) {
    guard let info else { return }
    waiting = !paused && now.timeIntervalSince(lastMotion) > 1.5
    if waiting && now.timeIntervalSince(lastMotion) > 7 && now.timeIntervalSince(lastRetry) > 5 {
      if retryCount >= 4 {
        error = "播放中断，请检查局域网或尝试其他播放方式。"
        pause(true)
        return
      }
      retryCount += 1
      lastRetry = now
      do { try load(info) } catch { self.error = error.localizedDescription }
    }

  }

  func track(_ kind: String, value: String) {
    #if os(macOS)
      if let mpv {
        if kind == "aid" { audio = value } else { subtitle = value }
        mpv.set(kind, value)
        return
      }
    #endif
    if kind == "sid" {
      subtitle = value
      return
    }
    guard !switchingAudio else { return }
    trackError = ""
    if value == "no" || clipID.isEmpty {
      audio = value
      native.isMuted = value == "no"
      return
    }
    let selected = UInt32(value) ?? 1
    guard selected > 0, let old = info else { return }
    switchingAudio = true
    audioTask = Task {
      defer { switchingAudio = false }
      do {
        let next = try await client.start(clipID, engine: "apple", audio: selected - 1)
        guard !Task.isCancelled, !finished else {
          await client.close(next.session)
          return
        }
        try load(next)
        sequence = 0
        elapsed = 0
        info = next
        audio = value
        native.isMuted = false
        await client.close(old.session)
      } catch {
        trackError = "音轨切换失败：" + error.localizedDescription
      }
    }
  }
}

extension PlayerModel {
  func reload() {
    guard let info else { return }
    do { try load(info) } catch { self.error = error.localizedDescription }
  }
}

extension PlayerModel {
  func setVolume(_ value: Double) {
    native.volume = Float(value)
    #if os(macOS)
      mpv?.set("volume", String(value * 100))
    #endif
  }
}

// A replaced item may report the old time or finish a cancelled seek. Keep the
// target across retries, then let normal progress drive all subsequent reloads.
struct PendingSeek {
  private(set) var destination: Double?
  private var generation = 0
  private var completed = false

  mutating func begin(_ time: Double) -> Int {
    generation += 1
    destination = time
    completed = false
    return generation
  }

  mutating func complete(_ id: Int, succeeded: Bool) {
    if id == generation { completed = succeeded }
  }

  mutating func accept(_ time: Double) -> Bool {
    guard let target = destination, completed, abs(time - target) < 2 else { return false }
    destination = nil
    return true
  }
}
