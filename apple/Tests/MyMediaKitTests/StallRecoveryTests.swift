import Testing

@testable import MyMediaKit

@Test func stallRecoveryHonorsThresholdsAndPlaybackState() {
  let start = ContinuousClock.now
  var recovery = StallRecovery(now: start)
  func action(_ elapsed: Duration, paused: Bool = false, switching: Bool = false)
    -> StallRecovery.Action
  {
    recovery.evaluate(
      at: start + elapsed, paused: paused, switchingAudio: switching, source: .online)
  }
  #expect(action(.milliseconds(1500)) == .playing)
  #expect(action(.seconds(7)) == .waiting)
  #expect(action(.seconds(8), paused: true) == .playing)
  #expect(action(.seconds(8), switching: true) == .waiting)
  #expect(action(.seconds(8)) == .reload)
  #expect(action(.seconds(13)) == .waiting)
  #expect(action(.seconds(14)) == .renew)
  recovery.motion(at: start + .seconds(15))
  #expect(action(.seconds(16)) == .playing)
}

@Test func stallRecoveryBypassesBufferBeforeRenewalAndLimitsRetries() {
  let start = ContinuousClock.now
  var recovery = StallRecovery(now: start)
  func action(_ seconds: Int, _ source: StallRecovery.Source) -> StallRecovery.Action {
    recovery.evaluate(
      at: start + .seconds(seconds), paused: false, switchingAudio: false, source: source)
  }
  #expect(action(8, .buffered) == .bypassBuffer)
  recovery.resetBudget()
  #expect(action(16, .online) == .reload)
  #expect(action(24, .localOrDisc) == .reload)
  #expect(action(32, .localOrDisc) == .reload)
  #expect(action(40, .online) == .renew)
  #expect(action(48, .online) == .failed)
}
