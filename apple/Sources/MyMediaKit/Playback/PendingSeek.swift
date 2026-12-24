import AVFoundation

// A replaced item may report the old time or finish a cancelled seek. Keep the
// target across retries, then let normal progress drive all subsequent reloads.
struct PendingSeek {
  private(set) var destination: Double?
  private(set) var skipOrigin: Double?
  private var generation = 0
  private var completed = false

  private(set) var priming = false

  // At 20 Mbps half a second of video spans about 19 separate 64 KiB
  // requests when AVPlayer walks backwards from an exact seek.
  static func shouldPrime(bitrate: Double, direct: Bool, buffered: Bool) -> Bool {
    direct && !buffered && bitrate >= 20_000_000
  }

  func isCurrent(_ id: Int) -> Bool {
    id == generation && destination != nil
  }

  mutating func begin(_ time: Double, prime: Bool = false, skipOrigin: Double? = nil) -> Int {
    // A buffered follow-up can replace a paused pre-read before its callback.
    // Keep the rate suppressed until the newest exact seek completes.
    priming = priming || prime
    generation += 1
    self.skipOrigin = skipOrigin
    destination = time
    completed = false
    return generation
  }

  mutating func complete(_ id: Int, succeeded: Bool) {
    guard isCurrent(id) else { return }
    priming = false
    completed = succeeded
  }

  mutating func accept(_ time: Double) -> Bool {
    guard let target = destination, completed, abs(time - target) < 2 else { return false }
    destination = nil
    return true
  }
}

// A reload can repeatedly finish seeking to the same frozen frame. Only reset
// the retry budget once playback advances within a single attempt.
struct PlaybackRetries {
  private var attempts = 0
  private var firstTime: Double?

  mutating func begin() -> Bool {
    guard attempts < 4 else { return false }
    attempts += 1
    firstTime = nil
    return true
  }

  mutating func observe(_ time: Double) {
    guard attempts > 0 else { return }
    if let firstTime {
      if time - firstTime >= 0.25 { self = PlaybackRetries() }
    } else {
      firstTime = time
    }
  }
}

extension PlayerModel {
  func seekNative(_ info: SessionInfo, interactive: Bool, skipOrigin: Double? = nil) {
    guard let item = native.currentItem else { return }
    let target = CMTime(seconds: current, preferredTimescale: 600)
    let prime =
      interactive && offline == nil && item.status == .readyToPlay && current > 0
      && PendingSeek.shouldPrime(
        bitrate: info.bitrate, direct: info.mode == "direct",
        buffered: item.loadedTimeRanges.contains { $0.timeRangeValue.containsTime(target) })
    let generation = pendingSeek.begin(current, prime: prime, skipOrigin: skipOrigin)
    item.cancelPendingSeeks()
    guard prime else {
      finishSeek(target, generation: generation)
      return
    }

    // Start a contiguous read at the preceding sync sample, then seek
    // exactly. The preliminary frame must never be recorded as progress.
    native.pause()
    let tolerance = CMTime(seconds: 2, preferredTimescale: 600)
    native.seek(
      to: target, toleranceBefore: tolerance, toleranceAfter: .zero
    ) { [weak self, weak item] completed in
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
    native.seek(
      to: target, toleranceBefore: .zero, toleranceAfter: .zero
    ) { [weak self] completed in
      Task { @MainActor in
        guard let self, !self.finished, self.pendingSeek.isCurrent(generation) else { return }
        let restoreRate = self.primingSeek
        self.pendingSeek.complete(generation, succeeded: completed)
        if restoreRate { self.native.rate = self.effectiveRate }
      }
    }
  }
}
