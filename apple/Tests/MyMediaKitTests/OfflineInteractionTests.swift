import Foundation
import MyMediaTransport
import SwiftData
import SwiftProtobuf
import SwiftUI
import Testing

@testable import MyMediaKit

private func offlineEpisode(_ number: Int) -> Clip {
  Clip.with {
    $0.id = String(number)
    $0.series = "测试"
    $0.title = "测试"
    $0.libraryID = "series"
    $0.workKey = "work"
    $0.season = "1"
    $0.episode = String(number)
    $0.path = "Episode-\(number).mp4"
    $0.playable = true
  }
}

@Test @MainActor func storageRanksWorksByReceivedBytesAndProtectsActiveCopies() throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let server = "file:///offline"
  #expect(StorageWork.grouped(try store.allCopies(server)).isEmpty)
  for index in 1...5 {
    var clip = offlineEpisode(index)
    if index == 5 { clip.libraryID = "another-library" }
    let row = try store.entry(server, clip: clip)
    row.size = index == 5 ? 1000 : 100
    row.received = index == 5 ? 350 : 100
    row.watched = index != 4
    if index == 2 { store.playing[row.key] = 1 }
    if index == 3 { row.queued = true }
  }
  try store.context.save()
  let copies = try store.allCopies(server)
  let works = StorageWork.grouped(copies)
  #expect(works.map(\.bytes) == [400, 350])
  #expect(works.map(\.title) == ["测试", "测试"])
  let space = DownloadSpace(copies, store: store)
  #expect(space.used == 750 && space.reclaimable == 100)
  let first = try #require(try store.lookup(server, item: "1"))
  #expect(space.watched == [first.key])
  try store.remove(first)
  let remaining = try store.allCopies(server)
  #expect(StorageWork.grouped(remaining).map(\.bytes) == [350, 300])
  #expect(DownloadSpace(remaining, store: store).watched.isEmpty)
}

@Test @MainActor func offlineMarkSnapshotIncludesAllDownloadPages() async throws {
  let address = "file:///offline-" + UUID().uuidString
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let downloads = try DownloadStore(directory: root)
  for index in 1...52 {
    var item = offlineEpisode(index)
    if index == 51 { item.workKey = "another-series" }
    let row = try downloads.entry(address, clip: item)
    row.size = 100
    row.received = index == 52 ? 35 : 100
    row.position = 20
  }
  try downloads.context.save()
  let batch = BatchMarks(client: PlaybackClient(address: address), clip: offlineEpisode(1))
  let rows = try await batch.candidates(store: downloads)
  #expect(rows.map(\.episode) == (1...50).map(String.init))
  let storage = try #require(UserDefaults(suiteName: root.lastPathComponent))
  defer { storage.removePersistentDomain(forName: root.lastPathComponent) }
  let marks = OfflineMarks(storage: storage)
  marks.markCopies(Array(rows.prefix(2)), address: address, watched: true, store: downloads)
  let copy = try #require(try downloads.lookup(address, item: "2"))
  #expect(copy.watched && copy.position == 0)
  #expect(try downloads.lookup(address, item: "3")?.position == 20)
  let restored = OfflineMarks(storage: storage)
  #expect(restored.value(address, item: "1")?.watched == true)
  #expect(restored.value(address, item: "3") == nil)
}

@Test @MainActor func offlineMarksIgnoreSupersededReplies() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let marks = OfflineMarks(storage: storage)
  let address = "file:///offline-" + name
  marks.record(address, item: "1", watched: false)
  var requests = [Bool]()
  await marks.flush(address) { request in
    requests.append(request.watched)
    if requests.count == 1 {
      try await Task.sleep(for: .milliseconds(15))
      marks.record(address, item: "1", watched: true)
      return WatchReply()
    }
    return WatchReply.with { $0.affected = 1 }
  } fetch: { _ in
    Issue.record("已被覆盖的操作不应重新加载媒体")
    return []
  }
  #expect(requests == [false, true])
  #expect(marks.resolved[address + "1"] == true)
  marks.record(address, item: "1", watched: false)
  await marks.flush(address) { request in
    WatchReply.with { $0.affected = request.watched ? 1 : 0 }
  } fetch: { _ in
    try await Task.sleep(for: .milliseconds(15))
    marks.record(address, item: "1", watched: true)
    return [offlineEpisode(1)]
  }
  #expect(marks.resolved[address + "1"] == true)
  #expect(marks.value(address, item: "1") == nil)
}

@Test @MainActor func downloadFailureClassifiesConnectTransport() {
  #expect(DownloadStore.transient(ConnectError(code: .unavailable, message: nil)))
  #expect(!DownloadStore.transient(ConnectError(code: .invalidArgument, message: nil)))
  let lost = ConnectError(code: .unknown, message: nil, exception: URLError(.networkConnectionLost))
  #expect(DownloadStore.transient(lost))
}

#if os(macOS)
  @Test @MainActor func downloadProgressShowsRunningWaitingAndProblemRows() async throws {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    let client = PlaybackClient(address: "file:///offline")
    let current = try store.entry(client.address, clip: offlineEpisode(1))
    current.queued = true
    current.size = 900
    current.received = 200
    current.problem = "连接中断"
    store.active = current.key
    store.bytesPerSecond = 1024
    let pending = try store.entry(client.address, clip: offlineEpisode(2))
    pending.queued = true
    try store.context.save()
    try await render(DownloadsView(client: client, store: store))
    try await render(DownloadStorage(store: store, server: client.address))
    try await render(
      DownloadButton(client: client, clip: offlineEpisode(1), episodes: [], compact: true))
    current.alternateVersions = Data([1])
    current.cacheVersions(
      Versions(versions: [], preferred: nil, recommended: nil), anchor: offlineEpisode(1))
    #expect(current.alternateVersions == nil)
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func downloadPickerReadsAvailableVersions() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let item = try #require(env["MYMEDIA_ITEM"])
    let clip = try #require(try await client.clips([item]).first)
    try await render(DownloadSelection(clip: clip, episodes: [], client: client) { _ in })
  }
#endif

@Test @MainActor func downloadsReturnToPreviousPageWhenLastCopyIsRemoved() throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let client = PlaybackClient(address: "file:///offline")
  let screen = DownloadsView(client: client, store: store)
  let copy = try store.entry(client.address, clip: offlineEpisode(51))
  let page = DownloadsView.visiblePage([copy], at: 50)
  #expect(page.rows.count == 1 && !page.more && page.offset == 50)
  store.active = copy.key
  screen.removeCopy(copy)
  #expect(!store.message.isEmpty)
  #expect(try store.rows(client.address).count == 1)
  store.active = nil
  screen.removeCopy(copy)
  let empty = try store.rows(client.address)
  #expect(empty.isEmpty)
  #expect(DownloadsView.visiblePage(empty, at: 50).offset == 0)
  #expect(DownloadsView.visiblePage(empty, at: 0).offset == 0)
}

@Test func downloadFlowOnlyOpensQueueAfterSubmission() {
  var flow = DownloadFlow()
  flow.open()
  #expect(flow.selecting)
  flow.selecting = false
  flow.closeSelection()
  #expect(flow.presented == nil)
  flow.open()
  var queued = [Clip]()
  flow.submit([offlineEpisode(1)]) { queued = $0 }
  #expect(flow.presented == nil && queued.count == 1)
  flow.selecting = false
  flow.closeSelection()
  #expect(flow.presented?.items == queued.map(\.id))
  flow.presented = nil
  flow.open()
  flow.selecting = false
  flow.closeSelection()
  #expect(flow.presented == nil)
}

@Test @MainActor func offlinePlaybackRejectsOversizedCompanionManifest() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let client = PlaybackClient(address: "file:///offline")
  let clip = offlineEpisode(1)
  let copy = try store.entry(client.address, clip: clip)
  var info = SessionInfo()
  info.sidecars = Array(repeating: "subtitle.srt", count: 33)
  do {
    try await store.companions(copy, info: info, url: root)
    Issue.record("字幕数量超过限制应拒绝下载")
  } catch let error as URLError {
    #expect(error.code == .badServerResponse)
  }
  info.sidecars = ["first.srt"]
  info.session = "test-session"
  info.duration = 100
  copy.playback = try info.serializedData()
  copy.size = 1
  copy.received = 1
  try Data([0]).write(to: copy.file(in: root))
  let playback = try #require(
    OfflinePlayback(store: store, client: client, clip: clip, native: true))
  defer { playback.finish() }
  #expect(playback.externalIndex("0") == nil)
  #expect(playback.externalIndex("1") == 0)
  #expect(playback.externalIndex("2") == nil)
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_DOWNLOAD_CAPTION_ITEM"] != nil))
@MainActor func downloadedChineseCaptionPlaysWithoutServer() async throws {
  let environment = ProcessInfo.processInfo.environment
  let client = PlaybackClient(address: try #require(environment["MYMEDIA_PLAYBACK_URL"]))
  var clip = offlineEpisode(1)
  clip.id = try #require(environment["MYMEDIA_DOWNLOAD_CAPTION_ITEM"])
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let copy = try store.entry(client.address, clip: clip)
  try await store.transfer(copy)
  let local = try #require(
    OfflinePlayback(store: store, client: client, clip: clip, native: true))
  defer { local.finish() }
  let index = try #require(local.externalIndex(local.session.selectedSubtitle()))
  let window = try local.subtitleWindow(index)
  #expect(!window.cues.isEmpty)
  #expect(local.session.url.isEmpty)
}

@Test @MainActor func offlinePlaybackRestoresExportedChineseTrackFromExistingCopy() throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let client = PlaybackClient(address: "file:///offline")
  let clip = offlineEpisode(4)
  let copy = try store.entry(client.address, clip: clip)
  var info = SessionInfo()
  info.session = "download"
  info.duration = 120
  info.subtitleMode = "zh"
  info.subtitle = "2"
  info.tracks = ["audio · aac", "subtitle · ass chi · cht", "subtitle · ass chi · chs"]
  info.sidecars = ["other.en.srt", "track-1.chi.ass", "track-2.chi.ass"]
  copy.playback = try info.serializedData()
  copy.size = 1
  copy.received = 1
  try Data([0]).write(to: copy.file(in: root))
  let text = "[Events]\nDialogue: 0,0:00:01.00,0:00:04.00,Default,,0,0,0,,本地简体字幕\n"
  try Data(text.utf8).write(to: store.sidecar(copy, index: 2))
  let local = try #require(
    OfflinePlayback(store: store, client: client, clip: clip, native: true))
  defer { local.finish() }
  let index = try #require(local.externalIndex(local.session.selectedSubtitle()))
  #expect(index == 2)
  #expect(try local.subtitleWindow(index).text(at: 2) == "本地简体字幕")
}

@Test func offlineSubtitleMappingRespectsDisabledMissingAndExternalTracks() {
  var info = SessionInfo()
  info.subtitleMode = "zh"
  info.tracks = ["subtitle · dvd_subtitle", "subtitle · webvtt", "subtitle · hdmv_pgs_subtitle"]
  info.sidecars = ["zh.srt", "track-1.und.srt", "track-2.chi.sup"]
  info.subtitle = "3"
  #expect(info.downloadedSubtitleIndex() == 2)
  info.subtitle = "1"
  #expect(info.downloadedSubtitleIndex() == nil)
  info.subtitle = "2"
  info.sidecars.removeLast()
  #expect(info.downloadedSubtitleIndex() == nil)
  info.subtitle = info.sidecarKey(0)
  #expect(info.downloadedSubtitleIndex() == 0)
  info.subtitleMode = "off"
  #expect(info.downloadedSubtitleIndex() == nil)
}
