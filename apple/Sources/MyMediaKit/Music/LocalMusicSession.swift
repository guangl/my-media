import AVFoundation
import Foundation
import Observation

@MainActor @Observable
final class LocalMusicSession {
  enum Mode: String, CaseIterable {
    case sequential = "顺序播放"
    case file = "文件循环"
    case single = "单曲循环"

    var icon: String {
      switch self {
      case .sequential: "text.line.first.and.arrowtriangle.forward"
      case .file: "repeat"
      case .single: "repeat.1"
      }
    }
  }

  let context: LocalMediaContext
  private(set) var timeline: LocalMusicTimeline?
  private(set) var index = 0
  private(set) var milliseconds = 0
  private(set) var ready = false
  private(set) var playing = false
  private(set) var waiting = false
  private(set) var error = ""
  var mode: Mode = .sequential {
    didSet { updateBoundary() }
  }
  var volume = 1.0 {
    didSet { player?.volume = Float(volume) }
  }
  @ObservationIgnored private var player: AVPlayer?
  @ObservationIgnored private var endTask: Task<Void, Never>?
  @ObservationIgnored private var failureTask: Task<Void, Never>?
  @ObservationIgnored private var seekTask: Task<Void, Never>?
  @ObservationIgnored private var startup = Startup(loadStarted: .now)
  @ObservationIgnored private var lastReport = ContinuousClock.now
  @ObservationIgnored private var retryPosition: LocalMediaPosition

  init(context: LocalMediaContext) {
    self.context = context
    retryPosition = context.start
  }

  var track: Range<Int> { timeline?.range(index) ?? 0..<1 }

  var fraction: Double {
    Double(milliseconds - track.lowerBound) / Double(track.count)
  }

  var next: LocalMusicTimeline.Step? {
    timeline?.step(to: index + 1, adjacentFile: context.nextFile != nil, wrap: mode == .file)
  }

  var previous: LocalMusicTimeline.Step? {
    timeline?.step(to: index - 1, adjacentFile: context.previousFile != nil, wrap: mode == .file)
  }

  func run() async {
    await run(item: AVPlayerItem(url: context.audioURL))
  }

  func run(item: AVPlayerItem) async {
    let native = AVPlayer(playerItem: item)
    native.volume = Float(volume)
    player = native
    error = ""
    timeline = nil
    observeEnd(item)
    startup = Startup(loadStarted: .now)
    defer {
      if player === native { close() }
    }
    while !Task.isCancelled && player === native {
      if item.status == .failed || native.status == .failed {
        fail("无法播放音频，请检查文件是否可用，或改用系统支持的音频格式。")
      } else if item.status == .readyToPlay && timeline == nil {
        prepare(item)
      } else if !ready, let timeout = startup.timeout(at: .now, loaded: timeline != nil) {
        fail(timeout)
      } else if ready && playing && seekTask == nil {
        waiting = native.timeControlStatus == .waitingToPlayAtSpecifiedRate
        sample()
      }
      try? await Task.sleep(for: .milliseconds(200))
    }
  }

  private func prepare(_ item: AVPlayerItem) {
    let duration = item.duration.seconds
    let measured = context.item.measuredSeconds
    let seconds = duration.isFinite && duration > 0 ? duration : measured
    guard let timeline = LocalMusicTimeline(units: context.units, seconds: seconds) else {
      fail("音频时长与曲目目录不符，请重新扫描文件。")
      return
    }
    self.timeline = timeline
    let target = timeline.resume(index: retryPosition.index, positionMs: retryPosition.positionMs)
    move(to: target, play: context.autoPlay)
  }

  private func observeEnd(_ item: AVPlayerItem) {
    let ends = NotificationCenter.default.notifications(
      named: AVPlayerItem.didPlayToEndTimeNotification, object: item
    ).map { _ in true }
    endTask = Task { [weak self, weak item] in
      for await _ in ends {
        guard !Task.isCancelled, let self, let item, player?.currentItem === item else { return }
        guard playing, seekTask == nil, ready else { continue }
        finish()
      }
    }
    let failures = NotificationCenter.default.notifications(
      named: AVPlayerItem.failedToPlayToEndTimeNotification, object: item
    ).map { _ in true }
    failureTask = Task { [weak self, weak item] in
      for await _ in failures {
        guard !Task.isCancelled, let self, let item, player?.currentItem === item else { return }
        fail("音频播放中断，请检查网络和文件。")
        return
      }
    }
  }

  private func finish() {
    guard let timeline else { return }
    if mode == .sequential, let nextFile = context.nextFile {
      milliseconds = timeline.starts[0]
      index = 0
      checkpoint(send: true)
      stop()
      nextFile()
    } else {
      move(to: timeline.starts[mode == .single ? index : 0], play: mode != .sequential)
    }
  }

  private func updateBoundary() {
    guard let timeline, let item = player?.currentItem else { return }
    // Stop the decoder at the actual CUE marker instead of looping on a delayed UI tick.
    item.forwardPlaybackEndTime =
      mode == .single && index + 1 < timeline.starts.count
      ? CMTime(value: Int64(track.upperBound), timescale: 1000) : .invalid
  }

  private func move(to target: Int, play: Bool) {
    guard let player, let timeline else { return }
    player.pause()
    seekTask?.cancel()
    player.currentItem?.cancelPendingSeeks()
    playing = play
    index = timeline.index(at: target)
    milliseconds = target
    waiting = play
    updateBoundary()
    seekTask = Task { [weak self] in
      guard !Task.isCancelled else { return }
      let time = CMTime(value: Int64(target), timescale: 1000)
      // Loading has finished. Count only the time spent on the native initial seek,
      // even if the main actor could not start this task immediately.
      if self?.ready == false { self?.startup.seekStarted = .now }
      let success = await player.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero)
      guard !Task.isCancelled, let self, self.player === player else { return }
      seekTask = nil
      guard success, player.currentItem?.status == .readyToPlay else {
        fail("无法定位到该曲目，请检查音频文件。")
        return
      }
      let initial = !ready
      ready = true
      if playing { start() }
      if initial { lastReport = .now }
      checkpoint(send: !initial)
    }
  }

  private func start() {
    #if os(iOS)
      do {
        try AVAudioSession.sharedInstance().setCategory(.playback, mode: .default)
      } catch {
        fail("无法启用音频输出，请重试。")
        return
      }
    #endif
    player?.play()
  }

  func toggle() {
    if playing {
      pause()
    } else if ready {
      playing = true
      if seekTask == nil { start() }
    }
  }

  func pause() {
    guard playing else { return }
    playing = false
    waiting = false
    player?.pause()
    sample(force: true)
  }

  func step(forward: Bool) {
    switch forward ? next : previous {
    case .file:
      let change = forward ? context.nextFile : context.previousFile
      close()
      change?()
    case .track(let target):
      select(target, play: playing)
    case nil:
      break
    }
  }

  func select(_ target: Int, play: Bool = true) {
    guard ready, let timeline, timeline.starts.indices.contains(target) else { return }
    move(to: timeline.starts[target], play: play)
  }

  func scrub(_ fraction: Double, play: Bool) {
    guard ready, let timeline else { return }
    move(to: timeline.target(index: index, fraction: fraction), play: play)
  }

  func sample(force: Bool = false) {
    guard ready, seekTask == nil, let player, let timeline,
      player.currentItem?.status == .readyToPlay, player.status != .failed,
      let time = Int(exactly: (player.currentTime().seconds * 1000).rounded())
    else { return }
    let previous = index
    let position = min(timeline.duration - 1, max(timeline.starts[0], time))
    if mode != .single { index = timeline.index(at: position) }
    milliseconds = max(track.lowerBound, min(track.upperBound - 1, position))
    checkpoint(send: force || index != previous || lastReport.duration(to: .now) >= .seconds(3))
  }

  private func checkpoint(send: Bool) {
    guard ready else { return }
    // Retain the last confirmed position between network updates. A failed seek
    // must not turn its unconfirmed destination into the next retry point.
    retryPosition = LocalMediaPosition(index: index, positionMs: milliseconds)
    guard send else { return }
    // AVPlayer and the scanner may disagree about container padding at the tail.
    let probedEnd = Int(exactly: (context.item.measuredSeconds * 1000).rounded())
    let position = probedEnd.map {
      $0 > 0 && $0 >= track.lowerBound ? min(milliseconds, $0) : milliseconds
    }
    context.report(LocalMediaPosition(index: index, positionMs: position ?? milliseconds))
    lastReport = .now
  }

  func close() {
    sample(force: true)
    stop()
  }

  private func fail(_ message: String) {
    error = message
    stop()
  }

  private func stop() {
    endTask?.cancel()
    failureTask?.cancel()
    seekTask?.cancel()
    seekTask = nil
    player?.pause()
    player?.replaceCurrentItem(with: nil)
    player = nil
    ready = false
    waiting = false
    playing = false
  }
}

extension LocalMusicSession {
  struct Startup {
    let loadStarted: ContinuousClock.Instant
    var seekStarted: ContinuousClock.Instant?

    func timeout(at now: ContinuousClock.Instant, loaded: Bool) -> String? {
      if !loaded {
        return loadStarted.duration(to: now) >= .seconds(30) ? "载入音频超时，请检查服务器连接。" : nil
      }
      guard let seekStarted, seekStarted.duration(to: now) >= .seconds(30) else { return nil }
      return "定位到曲目超时，请检查音频文件或服务器连接。"
    }
  }
}
