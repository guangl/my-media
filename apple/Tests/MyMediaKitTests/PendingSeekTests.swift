import Testing

@testable import MyMediaKit

@Test func onlyPrimeUnbufferedHighBitrateDirectSeeks() {
  #expect(PendingSeek.shouldPrime(bitrate: 35e6, direct: true, buffered: false))
  #expect(!PendingSeek.shouldPrime(bitrate: 35e6, direct: true, buffered: true))
  #expect(!PendingSeek.shouldPrime(bitrate: 35e6, direct: false, buffered: false))
  #expect(!PendingSeek.shouldPrime(bitrate: 1.8e6, direct: true, buffered: false))
}

@Test func intermediateFrameAndCancelledSeekCannotFinishNewSeek() {
  var seek = PendingSeek()
  let old = seek.begin(24.5, prime: true)
  #expect(seek.priming)
  let early = seek.accept(24)
  #expect(!early)
  let latest = seek.begin(30.5, prime: true)
  seek.complete(old, succeeded: true)
  #expect(!seek.isCurrent(old))
  #expect(seek.priming)
  seek.complete(latest, succeeded: true)
  #expect(!seek.priming)
  let reached = seek.accept(30.5)
  #expect(reached)
  #expect(!seek.isCurrent(latest))
}

@Test func bufferedReplacementsKeepRateSuppressedUntilFinalSeek() {
  var seek = PendingSeek()
  let initial = seek.begin(22, prime: true)
  let second = seek.begin(4)
  let latest = seek.begin(6)
  seek.complete(initial, succeeded: false)
  seek.complete(second, succeeded: true)
  #expect(seek.priming)
  seek.complete(latest, succeeded: true)
  #expect(!seek.priming)
  let reached = seek.accept(6)
  #expect(reached)
}
