import AVFoundation
import Foundation
import MediaPlayerCore
import MediaTransferCore
import MyMediaAPI
import MyMediaTransport
import SwiftData
import SwiftProtobuf
import Testing

@testable import MyMediaKit

@Test @MainActor func downloadVersionChoicesAndSubtitleFormats() throws {
  var primary = Clip()
  primary.id = "one"
  primary.path = "first.mp4"
  primary.season = "1"
  primary.episode = "1"
  primary.playable = true
  var alternate = primary
  alternate.id = "two"
  var second = primary
  second.id = "three"
  second.episode = "2"
  let rows = [primary, alternate, second]
  #expect(DownloadSelection.versions(rows, preferred: alternate) == Set(["two", "three"]))
  let ass = "Dialogue: 0,0:00:01.20,0:00:04.25,Default,,0,0,0,,{\\i1}第一行\\N第二行"
  let parsed = try SubtitleWindow.sidecar(Data(ass.utf8), name: "字幕.ass")
  #expect(parsed.text(at: 2) == "第一行\n第二行")
  #expect(parsed.text(at: 6).isEmpty)
  #expect(throws: URLError.self) { try SubtitleWindow.sidecar(Data([255]), name: "bad.vtt") }
}

@Test @MainActor func localDownloadIsolationAndPause() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  var clip = Clip()
  clip.id = "abc"
  clip.title = "电影测试"
  clip.playable = true
  clip.path = "abc.mp4"
  let store = try DownloadStore(directory: root)
  let row = try store.entry("a", clip: clip)
  #expect(try store.entry("a", clip: clip).key == row.key)
  #expect(try store.rows("b").isEmpty)
  #expect(try store.rows("a", search: "电影").count == 1)
  #expect(try store.rows("a", offset: 50).isEmpty)
  #expect(try store.rows("a", search: "错").isEmpty)
  store.enqueue([clip, clip], server: "a")
  #expect(store.active == row.key)
  #expect(throws: URLError.self) { try store.remove(row) }
  store.pause(row)
  for _ in 0..<40 where store.active != nil { try await Task.sleep(for: .milliseconds(10)) }
  #expect(!row.queued && store.active == nil)
  #expect(store.localFile(row) == nil)
  try store.remove(row)
  #expect(try store.rows("a").isEmpty)
  clip.path = "invalid.txt"
  #expect(throws: URLError.self) { try store.entry("a", clip: clip) }
}

#if os(macOS)
  // Requires a disposable NAS library and a clip large enough for multiple ranges.
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_TEST_PAUSED_COPY"] == "1"))
  @MainActor func quickResumeKeepsPreparedDownload() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PROBE_URL"])
    let id = try #require(env["MYMEDIA_PROBE_ITEM"])
    let clip = try #require(try await PlaybackClient(address: address).clips([id]).first)
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let store = try DownloadStore(directory: directory)
    let row = try store.entry(address, clip: clip)
    defer { if store.running(row) { store.pause(row) } }
    store.enqueue([clip], server: address)
    let deadline = ContinuousClock.now + .seconds(240)
    var lastProblem = ""
    while row.received == 0 && row.queued && ContinuousClock.now < deadline {
      if lastProblem != row.problem {
        lastProblem = row.problem
        print("Queue state", lastProblem)
      }
      try await Task.sleep(for: .milliseconds(20))
    }
    try #require(row.received > 0 && !row.ready, "Download did not start. \(row.problem)")
    let session = try #require(row.info?.session)
    store.pause(row)
    while store.running(row) && ContinuousClock.now < deadline {
      try await Task.sleep(for: .milliseconds(20))
    }
    let offset = row.received
    try #require(!row.queued && !store.running(row) && !row.ready)
    let expired = env["MYMEDIA_TEST_EXPIRE_SESSION"] == "1"
    if expired { await PlaybackClient(address: address).close(session) }
    let start = ContinuousClock.now
    store.enqueue([clip], server: address)
    while store.running(row) && ContinuousClock.now < deadline {
      try await Task.sleep(for: .milliseconds(50))
    }
    print("Resumed at", offset, "of", row.size, "in", start.duration(to: .now))
    let resumed = try #require(row.info?.session)
    #expect((resumed != session) == expired)
    #expect(row.problem.isEmpty && row.ready && !row.queued)
    #expect(store.localFile(row) != nil)
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func downloadResumeAndOfflinePlayback() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let item = try #require(env["MYMEDIA_ITEM"])
    let library = try #require(env["MYMEDIA_LIBRARY"])
    let request = CatalogQuery(library: library, search: "", filter: "").request(after: "")
    let page = try await SystemRPC(address).catalog(request: request)
    let clip = try #require(page.items.first { $0.id == item })
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    do {
      let store = try DownloadStore(directory: directory, chunk: 4096)
      let row = try store.entry(address, clip: clip)
      try await store.transfer(row, limit: 1)
      #expect(row.received == 4096 && !row.ready)
      let handle = try FileHandle(forWritingTo: row.file(in: directory))
      try handle.seekToEnd()
      try handle.write(contentsOf: Data([1, 2, 3]))
      try handle.close()
    }
    let store = try DownloadStore(directory: directory, chunk: 65536)
    let row = try #require(try store.lookup(address, item: item))
    #expect(row.received == 4096)
    try await store.transfer(row, limit: 1)
    #expect(row.received == 4096 + 65536)
    row.tag = "old"
    try await store.transfer(row, limit: 1)
    #expect(row.received == 65536)
    store.enqueue([clip], server: address)
    for _ in 0..<300 where store.active != nil { try await Task.sleep(for: .milliseconds(50)) }
    let file = try #require(store.localFile(row))
    let audioTracks = try await AVURLAsset(url: file).loadTracks(withMediaType: .audio)
    #expect(audioTracks.count == 2)
    #expect(row.info?.embeddedAudioCount == audioTracks.count)
    #expect(row.clip?.title == clip.title)
    let client = PlaybackClient(address: address)
    try await render(DownloadSelection(clip: clip, episodes: page.items, submit: { _ in }))
    try await render(DownloadsView(client: client, store: store))
    let companion = store.localAudio(row, index: 0)
    #expect(!FileManager.default.fileExists(atPath: companion.path))
    try await verifyOffline(store, row, clip)
    try store.remove(row)
    #expect(!FileManager.default.fileExists(atPath: file.path))
    #expect(!FileManager.default.fileExists(atPath: companion.path))
    #expect(FileManager.default.fileExists(atPath: clip.path))
  }

  @MainActor private func concurrentOfflineAccess(
    _ store: DownloadStore, _ client: PlaybackClient, _ clip: Clip, _ row: OfflineCopy
  ) async throws {
    let other = try #require(
      OfflinePlayback(store: store, client: client, clip: clip, native: true))
    #expect(store.playing[row.key] == 2)
    let model = PlayerModel(client: client, downloads: store)
    model.selectLocalAudio("1")
    model.native.replaceCurrentItem(with: AVPlayerItem(url: other.file))
    for value in ["1", "auto"] {
      model.selectLocalAudio(value)
      await model.audioTask?.value
      #expect(model.trackError.isEmpty)
    }
    model.close()
    other.finish()
    other.finish()
    #expect(store.playing[row.key] == 1)
    #expect(throws: URLError.self) { try store.remove(row) }
  }

  @MainActor private func verifyOffline(_ store: DownloadStore, _ row: OfflineCopy, _ clip: Clip)
    async throws
  {
    let server = row.server
    let offline = "http://127.0.0.1:1/" + UUID().uuidString
    row.server = offline
    store.persist()
    let client = PlaybackClient(address: offline)
    let player = PlayerModel(client: client, downloads: store)
    defer { player.close() }
    await player.open(clip, preload: true, fromStart: true)
    let copy = try #require(player.offline)
    try await concurrentOfflineAccess(store, client, clip, row)
    let index = try #require(copy.externalIndex(player.subtitle))
    #expect(try copy.subtitleWindow(index).text(at: 2) == "字幕测试")
    #expect(throws: URLError.self) { try store.remove(row) }
    try await render(OfflineCaptions(local: copy, index: index, time: 2))
    player.track("sid", value: player.subtitle)
    player.setVolume(0)
    player.pause(false)
    for _ in 0..<120 where player.current < 0.6 {
      player.tick()
      try await Task.sleep(for: .milliseconds(30))
    }
    player.pause(true)
    try #require(player.current > 0.4)
    player.close()
    let journal = ProgressJournal.shared
    let bytes = try #require(journal.pending(offline)[copy.session.session])
    let progress = try WatchRequest(serializedBytes: bytes)
    #expect(progress.offlineSource == row.info?.session)
    #expect(progress.position == row.position)
    let live = PlaybackClient(address: server)
    journal.record(progress, for: server)
    await journal.flush(live)
    let records = try await live.records("history", item: clip.id)
    #expect(records.records.contains { $0.session == progress.session })
    let replay = try await live.watch(progress)
    #expect(replay.affected == 0)
    row.server = server
    store.persist()
    var expectedPosition: Double?
    try await store.refreshPositions(server) { ids in
      let results = try await live.clips(ids)
      let remote = try #require(results.first { $0.id == clip.id })
      #expect(remote.hasProgress)
      expectedPosition = min(row.duration, remote.progress.position)
      return results
    }
    #expect(row.position == expectedPosition)
    UserDefaults.standard.removeObject(forKey: "MyMedia.pending." + offline)
  }
#endif

#if os(macOS)
  @Test @MainActor func downloadPaginationAndPausedRow() async throws {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    let address = "file:///no-service"
    var clip = Clip()
    clip.path = "one.mp4"
    clip.playable = true
    for index in 0..<51 {
      clip.id = String(index)
      clip.title = String(format: "电影 %03d", index)
      _ = try store.entry(address, clip: clip)
    }
    store.persist()
    let first = try store.rows(address)
    #expect(first.count == 50)
    #expect(try store.rows(address, lookAhead: true).count == 51)
    let last = try store.rows(address, offset: 50, lookAhead: true)
    #expect(last.map(\.item) == ["50"])
    try await render(DownloadsView(client: PlaybackClient(address: address), store: store))
    try store.remove(try #require(last.first))
    #expect(try store.rows(address, lookAhead: true).count == 50)
  }
#endif

@Test @MainActor func interruptedDownloadQueueWaitsOnlyForAffectedServer() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  #expect(DownloadStore.transient(URLError(.networkConnectionLost)))
  #expect(!DownloadStore.transient(URLError(.cannotWriteToFile)))
  var clip = Clip()
  clip.id = "first"
  clip.path = "film.mp4"
  clip.playable = true
  let store = try DownloadStore(directory: root)
  store.retryLater("a", delay: .seconds(2))
  store.enqueue([clip], server: "a")
  let waiting = try #require(try store.lookup("a", item: clip.id))
  #expect(waiting.queued && store.active == nil)
  store.enqueue([clip], server: "b")
  let other = try #require(try store.lookup("b", item: clip.id))
  #expect(store.active == other.key)
  store.pause(waiting)
  store.pause(other)
  for _ in 0..<40 where store.active != nil { try await Task.sleep(for: .milliseconds(10)) }
  #expect(!waiting.queued && !other.queued)
}

@Test @MainActor func conversionCapacityCanRecoverWithoutRetryingBadItems() {
  let busy = ConnectError(code: .invalidArgument, message: "兼容转换繁忙，请稍后重试")
  #expect(DownloadStore.transient(busy))
  #expect(!DownloadStore.transient(ConnectError(code: .invalidArgument, message: "条目不可播放")))
}

@Test @MainActor func downloadRenewsInvalidatedSessionOnlyOnce() async throws {
  let url = URL(string: "http://localhost/media")!
  for code in [404, 410, 412, 408, 502, 503, 504, 416, 200] {
    let reply = try #require(
      HTTPURLResponse(url: url, statusCode: code, httpVersion: nil, headerFields: nil))
    var calls = 0
    do {
      try await MediaTransfer.renewingSession {
        calls += 1
        _ = try MediaTransfer.checkedResponse(reply, status: 206)
      }
      Issue.record("An invalid range reply was accepted")
    } catch {
      #expect(calls == ([404, 410, 412].contains(code) ? 2 : 1))
      #expect(DownloadStore.transient(error) == [408, 502, 503, 504].contains(code))
    }
  }
  var attempts = 0
  try await MediaTransfer.renewingSession {
    attempts += 1
    let reply = try #require(
      HTTPURLResponse(
        url: url, statusCode: attempts == 1 ? 404 : 206, httpVersion: nil,
        headerFields: nil))
    _ = try MediaTransfer.checkedResponse(reply, status: 206)
  }
  #expect(attempts == 2)
}

@Test @MainActor func downloadCompletedBeforeCrashSurvivesOfflineRestart() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  var clip = Clip()
  clip.id = "complete"
  clip.path = "video.mp4"
  let server = "file:///offline"
  do {
    let store = try DownloadStore(directory: root)
    let row = try store.entry(server, clip: clip)
    try Data([1, 2, 3]).write(to: row.file(in: root))
    row.size = 3
    row.received = 3
    row.queued = true
    var info = SessionInfo()
    info.session = "original"
    info.duration = 60
    row.playback = try info.serializedData()
    row.position = 12
    store.persist()
  }
  let store = try DownloadStore(directory: root)
  store.resumeQueue()
  for _ in 0..<50 where store.active != nil { try await Task.sleep(for: .milliseconds(10)) }
  let row = try #require(try store.lookup(server, item: clip.id))
  #expect(!row.queued && row.problem.isEmpty)
  let playback = try #require(
    OfflinePlayback(store: store, client: PlaybackClient(address: server), clip: clip, native: true)
  )
  defer { playback.finish() }
  #expect(playback.session.position == 12)
  #expect(try Data(contentsOf: playback.file) == Data([1, 2, 3]))
}

@Test @MainActor func restartKeepsCompletedDownloadAndRetriesTruncatedCopy() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let address = "file:///no-service"
  let bytes = Data([1, 2, 3, 4])
  do {
    let store = try DownloadStore(directory: root)
    for name in ["complete", "truncated"] {
      var clip = Clip()
      clip.id = name
      clip.title = name
      clip.path = name + ".mp4"
      let row = try store.entry(address, clip: clip)
      var info = SessionInfo()
      info.session = "original"
      info.duration = 60
      row.playback = try info.serializedData()
      row.position = 12
      row.received = Int64(bytes.count)
      row.size = row.received
      // Simulate a crash after the last checkpoint but before queue cleanup.
      row.queued = true
      let data = name == "complete" ? bytes : Data(bytes.prefix(2))
      try data.write(to: row.file(in: root))
    }
    try store.context.save()
  }
  let reopened = try DownloadStore(directory: root)
  let complete = try #require(try reopened.lookup(address, item: "complete"))
  let truncated = try #require(try reopened.lookup(address, item: "truncated"))
  reopened.resumeQueue()
  for _ in 0..<100 where reopened.active != nil { try await Task.sleep(for: .milliseconds(10)) }
  #expect(!complete.queued && complete.problem.isEmpty)
  #expect(complete.position == 12 && complete.info?.session == "original")
  let file = try #require(reopened.localFile(complete))
  #expect(try Data(contentsOf: file) == bytes)
  #expect(reopened.localFile(truncated) == nil)
  #expect(!truncated.problem.isEmpty)
}

@Test @MainActor func downloadedBitmapPairAndCompanionsStayInTheCopy() throws {
  let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let store = try DownloadStore(directory: directory)
  let client = PlaybackClient(address: "http://127.0.0.1:1")
  var clip = Clip()
  clip.id = "bitmap"
  clip.path = "movie.mp4"
  let row = try store.entry(client.address, clip: clip)
  var info = SessionInfo()
  info.duration = 120
  info.session = "download"
  info.sidecars = ["../../movie.idx", "movie.sup", "movie.mks"]
  info.externalAudio = ["../movie.flac"]
  row.playback = try info.serializedData()
  row.size = 3
  row.received = 3
  let index = store.sidecar(row, index: 0)
  let paired = index.appendingPathExtension("sub")
  let audio = store.localAudio(row, index: 0)
  let files = [
    try row.file(in: directory), index, paired, audio, store.sidecar(row, index: 1),
    store.sidecar(row, index: 2),
  ]
  for file in files { try Data([1, 2, 3]).write(to: file) }
  let local = try #require(OfflinePlayback(store: store, client: client, clip: clip, native: false))
  #expect(local.companionAudio == [audio])
  #expect(try local.graphicFile(0, paired: true) == paired)
  #expect(try local.graphicFile(2) == files.last)
  try FileManager.default.removeItem(at: paired)
  #expect(throws: URLError.self) { try local.graphicFile(0, paired: true) }
  try FileManager.default.createSymbolicLink(at: paired, withDestinationURL: audio)
  #expect(throws: URLError.self) { try local.graphicFile(0, paired: true) }
  local.finish()
  try store.remove(row)
  #expect(files.allSatisfy { !FileManager.default.fileExists(atPath: $0.path) })
}

@Test @MainActor func downloadedPosterCaptionSeparatesEpisodeFromTitle() {
  var episode = Clip()
  episode.series = "长篇剧名"
  episode.season = "1"
  episode.episode = "11"
  let copy = OfflineCopy(server: "home", clip: episode)
  copy.received = 390_300_000
  let size = ByteCountFormatter.string(fromByteCount: copy.received, countStyle: .file)
  #expect(copy.downloadCaption == "S1 E11 · " + size)
  let movie = OfflineCopy(server: "home", clip: Clip())
  movie.received = copy.received
  #expect(movie.downloadCaption == size)
}
