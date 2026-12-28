import AVFoundation
import Foundation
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

@Test @MainActor func playbackEndBelongsToCurrentItemAndSeek() async throws {
  let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  defer { model.close() }
  let old = AVPlayerItem(asset: AVMutableComposition())
  let item = AVPlayerItem(asset: AVMutableComposition())
  model.native.replaceCurrentItem(with: item)
  model.paused = false
  model.waiting = true
  model.watchEnd(of: item)
  let center = NotificationCenter.default
  center.post(name: AVPlayerItem.didPlayToEndTimeNotification, object: item)
  model.watchEnd(of: item)
  center.post(name: AVPlayerItem.didPlayToEndTimeNotification, object: old)
  center.post(name: AVPlayerItem.playbackStalledNotification, object: item)
  try await Task.sleep(for: .milliseconds(30))
  #expect(!model.ended)
  center.post(name: AVPlayerItem.didPlayToEndTimeNotification, object: item)
  for _ in 0..<100 where !model.ended { try await Task.sleep(for: .milliseconds(10)) }
  #expect(model.ended && model.paused && !model.waiting)
}

@Test @MainActor func endDuringScrubDoesNotReplaceTheRequestedCreditPosition() async throws {
  let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  defer { model.close() }
  let item = AVPlayerItem(asset: AVMutableComposition())
  model.native.replaceCurrentItem(with: item)
  model.paused = false
  model.current = 1340.87
  model.watchEnd(of: item)
  let generation = model.pendingSeek.begin(model.current)
  NotificationCenter.default.post(name: AVPlayerItem.didPlayToEndTimeNotification, object: item)
  try await Task.sleep(for: .milliseconds(50))
  #expect(!model.ended && !model.paused && model.pendingSeek.isCurrent(generation))
  model.pendingSeek.complete(generation, succeeded: true)
  let accepted = model.acceptSeek(at: model.current)
  #expect(accepted)
  NotificationCenter.default.post(name: AVPlayerItem.didPlayToEndTimeNotification, object: item)
  for _ in 0..<100 where !model.ended { try await Task.sleep(for: .milliseconds(10)) }
  #expect(model.ended && model.paused)
}

@Test @MainActor func closingAfterScrubSavesRequestedPositionDespiteOldClock() async throws {
  for destination in [840.0, 120.0, 0.0] {
    let address = "file:///resume-" + UUID().uuidString
    let player = PlayerModel(client: PlaybackClient(address: address), downloads: nil)
    let session = UUID().uuidString
    player.info = .with {
      $0.session = session
      $0.duration = 1421
    }
    player.ready = true
    player.seek(840)
    if destination != 840 { player.seek(destination) }
    player.current = min(destination, 6.68)
    player.close()
    let journal = ProgressJournal.shared
    let data = try #require(journal.pending(address)[session])
    let saved = try WatchRequest(serializedBytes: data)
    #expect(saved.position == destination)
    #expect(!saved.watched)
    await journal.replay(address) { _ in }
  }
}

@Test @MainActor func closingWhileLoadingOnlySavesAnExplicitJump() async throws {
  for jump in [false, true] {
    let address = "file:///loading-" + UUID().uuidString
    let player = PlayerModel(client: PlaybackClient(address: address), downloads: nil)
    let session = UUID().uuidString
    player.info = .with {
      $0.session = session
      $0.duration = 1421
    }
    player.current = 836
    if jump { player.seek(player.current + 80) }
    player.close()
    let journal = ProgressJournal.shared
    if jump {
      let bytes = try #require(journal.pending(address)[session])
      let sample = try WatchRequest(serializedBytes: bytes)
      #expect(sample.position == 916)
      await journal.replay(address) { _ in }
    } else {
      #expect(journal.pending(address).isEmpty)
    }
  }
}

@Test func replacingTimelineDoesNotRecyclePendingSeekIDs() {
  var seek = PendingSeek()
  let old = seek.begin(60, prime: true, skipOrigin: 10)
  seek.invalidate()
  #expect(!seek.isCurrent(old) && !seek.priming && seek.skipOrigin == nil)
  let latest = seek.begin(60, prime: true)
  seek.complete(old, succeeded: true)
  #expect(seek.isCurrent(latest) && seek.priming)
  let early = seek.accept(60)
  #expect(!early)
  seek.complete(latest, succeeded: true)
  let accepted = seek.accept(60)
  #expect(accepted)
}
