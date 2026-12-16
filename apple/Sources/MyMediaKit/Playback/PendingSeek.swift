// A replaced item may report the old time or finish a cancelled seek. Keep the
// target across retries, then let normal progress drive all subsequent reloads.
struct PendingSeek {
  private(set) var destination: Double?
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

  mutating func begin(_ time: Double, prime: Bool = false) -> Int {
    // A buffered follow-up can replace a paused pre-read before its callback.
    // Keep the rate suppressed until the newest exact seek completes.
    priming = priming || prime
    generation += 1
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
