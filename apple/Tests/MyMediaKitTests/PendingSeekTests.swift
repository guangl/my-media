import AVFoundation
import Combine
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
    if jump { player.skipBy(80) }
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

@MainActor private func systemRateEvent(
  _ player: AVPlayer, reason: AVPlayer.RateDidChangeReason = .setRateCalled
) -> Notification {
  Notification(
    name: AVPlayer.rateDidChangeNotification, object: player,
    userInfo: [AVPlayer.rateDidChangeReasonKey: reason.rawValue])
}

@Test @MainActor func pictureInPicturePauseAndResumeUpdateLiveActivityAndRestoreSpeed() async throws
{
  let player = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  defer {
    player.info = nil
    player.close()
  }
  let actions = PhoneActions()
  var status: PhoneActions.Status?
  actions.publish = { _, value in status = value }
  player.ready = true
  player.current = 25
  player.speed = 1.5
  player.pause(false)
  player.setRate(2, boost: true)
  let observer = NotificationCenter.default.publisher(
    for: AVPlayer.rateDidChangeNotification, object: player.native
  ).receive(on: DispatchQueue.main).sink { event in
    player.handleSystemRateChange(event, inPictureInPicture: true)
  }
  defer { observer.cancel() }
  player.native.pause()
  for _ in 0..<100 where !player.paused { try await Task.sleep(for: .milliseconds(10)) }
  player.info = .with { $0.duration = 100 }
  actions.playback(player, clip: Clip())
  #expect(player.paused && !player.temporary && player.effectiveRate == 0)
  #expect(status?.phase == "已暂停" && status?.paused == true)
  player.native.play()
  for _ in 0..<100 where player.paused { try await Task.sleep(for: .milliseconds(10)) }
  actions.playback(player, clip: Clip())
  #expect(!player.paused && player.native.rate == 1.5)
  #expect(status?.phase == "正在播放" && status?.summary == "剩余 00:50")
  player.error = "播放中断"
  actions.playback(player, clip: Clip())
  #expect(status == nil && actions.player == nil)
  player.error = ""
  actions.playback(player, clip: Clip())
  player.ended = true
  actions.playback(player, clip: Clip())
  #expect(status == nil && actions.player == nil)
}

@Test @MainActor func internalRateChangesDoNotMasqueradeAsPictureInPictureCommands() {
  let player = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  defer { player.close() }
  player.ready = true
  player.paused = false
  let event = systemRateEvent(player.native)
  player.handleSystemRateChange(systemRateEvent(AVPlayer()), inPictureInPicture: true)
  player.handleSystemRateChange(event, inPictureInPicture: false)
  player.handleSystemRateChange(
    systemRateEvent(player.native, reason: .setRateFailed), inPictureInPicture: true)
  #expect(!player.paused)
  _ = player.pendingSeek.begin(40, prime: true)
  player.handleSystemRateChange(event, inPictureInPicture: true)
  #expect(!player.paused && player.primingSeek)
  player.pendingSeek.invalidate()
  player.switchingAudio = true
  player.handleSystemRateChange(event, inPictureInPicture: true)
  #expect(!player.paused)
  player.switchingAudio = false
  player.handleSystemRateChange(
    systemRateEvent(player.native, reason: .audioSessionInterrupted), inPictureInPicture: false)
  #expect(player.paused)
}
