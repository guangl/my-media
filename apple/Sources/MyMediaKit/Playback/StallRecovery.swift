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

struct StallRecovery {
  enum Action { case playing, waiting, bypassBuffer, reload, renew, failed }
  enum Source { case buffered, online, localOrDisc }

  private var lastMotion: ContinuousClock.Instant
  private var lastRetry: ContinuousClock.Instant?
  private var retries = PlaybackRetries()

  init(now: ContinuousClock.Instant = .now) {
    lastMotion = now
  }

  mutating func resetBudget() {
    retries = PlaybackRetries()
  }

  mutating func motion(at now: ContinuousClock.Instant = .now, position: Double? = nil) {
    lastMotion = now
    if let position { retries.observe(position) }
  }

  mutating func evaluate(
    at now: ContinuousClock.Instant, paused: Bool, switchingAudio: Bool, source: Source
  ) -> Action {
    let stalled = lastMotion.duration(to: now)
    guard !paused, stalled > .milliseconds(1500) else { return .playing }
    guard !switchingAudio, stalled > .seconds(7),
      lastRetry.map({ $0.duration(to: now) > .seconds(5) }) ?? true
    else { return .waiting }
    guard retries.begin() else { return .failed }
    if source == .buffered { return .bypassBuffer }
    let renew = lastRetry != nil && source == .online
    lastRetry = now
    return renew ? .renew : .reload
  }
}
