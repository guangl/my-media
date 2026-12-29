import Foundation
import MyMediaAPI
import MyMediaTransport
import SwiftData
import SwiftProtobuf
import Testing

@testable import MyMediaKit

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
