import AVFoundation
import Foundation
import MyMediaAPI
import Testing

@testable import MyMediaKit

private func cueMarkers(_ times: [UInt64]) -> [Mymedia_V1_ContentUnit] {
  times.map { time in
    var unit = Mymedia_V1_ContentUnit()
    unit.startMs = time
    return unit
  }
}

@Test func musicUsesAbsoluteMillisecondsAndHonorsTheSelectedCue() throws {
  let timeline = try #require(
    LocalMusicTimeline(units: cueMarkers([133, 59_133, 120_160]), seconds: 182.75))
  #expect(timeline.range(0) == 133..<59_133)
  #expect(timeline.range(2) == 120_160..<182_750)
  #expect(timeline.index(at: 59_132) == 0)
  #expect(timeline.index(at: 59_133) == 1)
  #expect(timeline.index(at: 181_001) == 2)
  #expect(timeline.resume(index: 1, positionMs: 75_040) == 75_040)
  #expect(timeline.resume(index: 1, positionMs: 0) == 59_133)
  #expect(timeline.resume(index: 1, positionMs: 120_160) == 59_133)
  #expect(timeline.resume(index: 12, positionMs: 75_040) == 133)
}

@Test func musicScrubbingStaysWithinOneTrack() throws {
  let timeline = try #require(LocalMusicTimeline(units: cueMarkers([0, 750, 850]), seconds: 2))
  #expect(timeline.target(index: 1, fraction: -1) == 750)
  #expect(timeline.target(index: 1, fraction: 0.5) == 800)
  #expect(timeline.target(index: 1, fraction: 1) == 849)
  #expect(timeline.target(index: 2, fraction: 3) == 1999)
  #expect(timeline.target(index: 2, fraction: .nan) == 850)
}

@Test func musicSkipsFollowTracksBeforeCrossingFilesOrWrapping() throws {
  let timeline = try #require(LocalMusicTimeline(units: cueMarkers([0, 1000]), seconds: 2))
  #expect(timeline.step(to: 1, adjacentFile: true, wrap: true) == .track(1))
  #expect(timeline.step(to: 2, adjacentFile: true, wrap: true) == .file)
  #expect(timeline.step(to: 2, adjacentFile: false, wrap: true) == .track(0))
  #expect(timeline.step(to: -1, adjacentFile: false, wrap: true) == .track(1))
  #expect(timeline.step(to: -1, adjacentFile: false, wrap: false) == nil)
  let single = try #require(LocalMusicTimeline(units: cueMarkers([0]), seconds: 12))
  #expect(single.step(to: 1, adjacentFile: false, wrap: true) == nil)
  #expect(single.step(to: -1, adjacentFile: true, wrap: false) == .file)
}

@Test func musicDeclinesCorruptAndOutdatedTimelines() {
  for times: [UInt64] in [[], [0, 0], [12, 5], [0, 1000], [.max]] {
    #expect(LocalMusicTimeline(units: cueMarkers(times), seconds: 1) == nil)
  }
  for invalid: Double in [.infinity, .nan, -1, 0] {
    #expect(LocalMusicTimeline(units: cueMarkers([0]), seconds: invalid) == nil)
  }
}

private func silentMusicFixture(_ url: URL) throws {
  let format = try #require(AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 1))
  let samples = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 88_200))
  samples.frameLength = samples.frameCapacity
  let data = try #require(samples.floatChannelData?.pointee)
  data.initialize(repeating: 0, count: Int(samples.frameLength))
  let audio = try AVAudioFile(forWriting: url, settings: format.settings)
  try audio.write(from: samples)
}

@Test func musicStartupTimesOutOnlyThePendingOperation() {
  let start = ContinuousClock.now
  var startup = LocalMusicSession.Startup(loadStarted: start)
  #expect(startup.timeout(at: start + .seconds(29), loaded: false) == nil)
  #expect(startup.timeout(at: start + .seconds(30), loaded: false) != nil)
  // The item has loaded, but the seek task has not had a turn on the main actor yet.
  let resumed = start + .seconds(47)
  #expect(startup.timeout(at: resumed, loaded: true) == nil)
  startup.seekStarted = resumed
  #expect(startup.timeout(at: resumed + .seconds(29), loaded: true) == nil)
  #expect(startup.timeout(at: resumed + .seconds(30), loaded: true) != nil)
}

@Test @MainActor func musicSeeksAndReportsTheNativeClockWhilePaused() async throws {
  let file = FileManager.default.temporaryDirectory
    .appending(path: UUID().uuidString + ".caf")
  defer { try? FileManager.default.removeItem(at: file) }
  try silentMusicFixture(file)
  var reports: [LocalMediaPosition] = []
  var next = false
  var clip = Clip()
  clip.measuredSeconds = 2
  let context = LocalMediaContext(
    item: clip, units: cueMarkers([100, 1000]), total: 2,
    start: .init(index: 1, positionMs: 1200), audioURL: file,
    page: { _ in Data() }, chapter: { _ in "" },
    report: { reports.append($0) }, autoPlay: false, previousFile: nil, nextFile: { next = true })
  let session = LocalMusicSession(context: context)
  session.volume = 0
  let run = Task { await session.run() }
  defer {
    session.close()
    run.cancel()
  }
  for _ in 0..<100 where !session.ready && session.error.isEmpty {
    try await Task.sleep(for: .milliseconds(50))
  }
  try #require(session.ready, "首次定位失败。\(session.error)")
  #expect(!session.playing && reports.isEmpty)
  session.sample(force: true)
  #expect(reports.last == LocalMediaPosition(index: 1, positionMs: 1200))
  session.mode = .single
  session.step(forward: false)
  for _ in 0..<100 where reports.count == 1 {
    try await Task.sleep(for: .milliseconds(30))
  }
  #expect(reports.last == LocalMediaPosition(index: 0, positionMs: 100))
  session.scrub(0.5, play: false)
  for _ in 0..<100 where reports.count == 2 {
    try await Task.sleep(for: .milliseconds(30))
  }
  #expect(reports.last == LocalMediaPosition(index: 0, positionMs: 550))
  session.select(1, play: false)
  for _ in 0..<100 where reports.count == 3 {
    try await Task.sleep(for: .milliseconds(30))
  }
  session.step(forward: true)
  #expect(next && !session.ready)
}

@Test @MainActor func musicRetriesAfterStreamFailureFromLastConfirmedPosition() async throws {
  let file = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".caf")
  defer { try? FileManager.default.removeItem(at: file) }
  try silentMusicFixture(file)
  var reports: [LocalMediaPosition] = []
  let context = LocalMediaContext(
    item: Clip(), units: cueMarkers([0, 1000]), total: 2,
    start: .init(index: 0, positionMs: 410), audioURL: file,
    page: { _ in Data() }, chapter: { _ in "" },
    report: { reports.append($0) }, autoPlay: false, previousFile: nil, nextFile: nil)
  let session = LocalMusicSession(context: context)
  session.volume = 0
  let first = AVPlayerItem(url: file)
  let run = Task { await session.run(item: first) }
  defer {
    session.close()
    run.cancel()
  }
  for _ in 0..<100 where !session.ready && session.error.isEmpty {
    try await Task.sleep(for: .milliseconds(50))
  }
  try #require(session.ready, "首次定位失败。\(session.error)")
  session.select(1, play: false)
  for _ in 0..<100 where reports.isEmpty {
    try await Task.sleep(for: .milliseconds(30))
  }
  session.scrub(0.42, play: false)
  for _ in 0..<100 where reports.count == 1 {
    try await Task.sleep(for: .milliseconds(30))
  }
  let confirmed = LocalMediaPosition(index: 1, positionMs: 1420)
  try #require(reports.last == confirmed)
  NotificationCenter.default.post(
    name: AVPlayerItem.failedToPlayToEndTimeNotification, object: first)
  for _ in 0..<100 where session.error.isEmpty {
    try await Task.sleep(for: .milliseconds(30))
  }
  try #require(!session.ready && !session.error.isEmpty)
  await run.value
  let retry = Task { await session.run() }
  defer { retry.cancel() }
  for _ in 0..<100 where !session.ready {
    try await Task.sleep(for: .milliseconds(50))
  }
  try #require(session.ready && session.error.isEmpty)
  #expect(reports.count == 2)
  #expect(session.index == 1 && session.milliseconds == confirmed.positionMs)
  session.close()
  #expect(reports.last == confirmed)
}
