import Foundation
import SwiftProtobuf
import SwiftUI
import Testing

@testable import MyMediaKit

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

@Test @MainActor func downloadStagesAndCancelDuringPreparation() async throws {
  let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let store = try DownloadStore(directory: directory)
  var clip = Clip()
  clip.id = "mkv"
  clip.path = "season.mkv"
  clip.playable = true
  #expect(DownloadAction.resolve(store, server: "home", item: clip.id) == .start)
  let row = try store.entry("home", clip: clip)
  #expect(store.phase(row) == .paused)
  #expect(DownloadAction.resolve(store, server: "home", item: clip.id) == .resume)
  row.queued = true
  #expect(store.phase(row) == .waiting)
  #expect(DownloadAction.resolve(store, server: "home", item: clip.id) == .progress)
  row.problem = "连接中断"
  #expect(store.phase(row) == .retrying)
  row.queued = false
  #expect(store.phase(row) == .failed)
  #expect(DownloadAction.resolve(store, server: "home", item: clip.id) == .retry)
  store.enqueue([clip], server: "home")
  #expect(store.phase(row) == .preparing)
  #expect(store.displayedBytes(row) == 0)
  await store.cancelDownload(row)
  #expect(try store.rows("home").isEmpty)
  #expect(store.active == nil)
  #expect(DownloadStore.failureMessage(URLError(.cannotWriteToFile)).contains("剩余空间"))
}

@Test @MainActor func partialNetworkProgressNeverMakesAnUnverifiedFilePlayable() {
  let copy = OfflineCopy(server: "home", clip: Clip())
  copy.size = 64 << 20
  copy.received = 4 << 20
  var sample = DownloadProgress(received: copy.received, size: copy.size)
  sample.add(128 << 10, now: 100)
  #expect(sample.received == copy.received + (128 << 10))
  #expect(sample.rate == 0 && sample.shouldPublish)
  sample.add(32 << 20, now: 101)
  #expect(sample.rate == Double(32 << 20))
  #expect(sample.received == (36 << 20) + (128 << 10))
  sample.add(Int64.max, now: 102)
  #expect(sample.received == copy.size)
  #expect(!copy.ready && copy.received == 4 << 20)
}

@Test func downloadRateExcludesInitialWaitAndResetsAfterSuspension() {
  var sample = DownloadProgress(received: 512 << 20, size: 1 << 30)
  sample.add(48_000, now: 8)
  #expect(sample.rate == 0 && sample.shouldDisplay && sample.shouldPublish)
  sample.add(1_000_000, now: 8.1)
  #expect(!sample.shouldDisplay && !sample.shouldPublish)
  sample.add(10_000_000, now: 9)
  #expect(sample.currentRate(now: 9) == 11_000_000)
  for second in 10...13 {
    sample.add(5_000_000, now: Double(second))
  }
  #expect(sample.currentRate(now: 13) == 5_000_000)
  #expect(sample.currentRate(now: 18) == 0)
  sample.add(16_384, now: 18)
  #expect(sample.rate == 0)
  sample.add(3_000_000, now: 18.5)
  #expect(sample.rate == 6_000_000)
}

#if os(macOS)
  @Test @MainActor func phoneDownloadActionsStayIdleWhileRowsAreRendered() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    let client = PlaybackClient(address: "file:///offline")
    var clip = Clip()
    clip.id = "episode"
    clip.series = "潮汐"
    clip.season = "1"
    clip.episode = "2"
    clip.path = "episode.mp4"
    let row = try store.entry(client.address, clip: clip)
    row.size = 1024
    row.received = 128
    row.position = 15
    var actions = 0
    func view() -> some View {
      PhoneDownloadRow(
        client: client, store: store, row: row, playable: row.ready, queue: { [$0] },
        batch: { actions += 1 }, remove: { actions += 1 })
    }
    try await render(view())
    row.problem = "连接中断"
    try await render(view())
    row.problem = ""
    row.queued = true
    try await render(view())
    row.queued = false
    row.received = row.size
    try await render(view())
    #expect(actions == 0 && store.active == nil)
    #expect(try store.rows(client.address).first?.position == 15)
  }
#endif
