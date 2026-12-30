import AVFoundation
import Foundation
import MediaTransferCore
import SwiftData
import SwiftProtobuf
import SwiftUI
import Testing

@testable import MyMediaKit

@Test @MainActor func localAlternativesRequireConfirmedCutAndCurrentRevision() throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  var original = Clip()
  original.id = "original"
  original.libraryID = "series"
  original.season = "1"
  original.episode = "12"
  original.revision = "4"
  original.path = "episode.mkv"
  original.playable = true
  var alternate = original
  alternate.id = "alternate"
  alternate.revision = "2"
  alternate.path = "episode.mp4"
  let copy = try store.entry("home", clip: alternate)
  var info = SessionInfo()
  info.session = "download"
  info.duration = 60
  copy.playback = try info.serializedData()
  copy.size = 3
  copy.received = 3
  try Data([1, 2, 3]).write(to: copy.file(in: root))
  #expect(store.preferredLocal("home", for: original) == nil)
  let files = [original, alternate].map {
    Versions.File(
      id: $0.id, revision: $0.revision, path: $0.path,
      technical: "", bytes: nil, mbps: nil, playable: true)
  }
  copy.cacheVersions(Versions(versions: files, preferred: nil, recommended: nil), anchor: alternate)
  try store.context.save()
  #expect(store.preferredLocal("home", for: original)?.id == alternate.id)
  #expect(store.preferredLocal("other", for: original) == nil)
  var changed = original
  changed.episode = "13"
  #expect(store.preferredLocal("home", for: changed) == nil)
  changed = original
  changed.revision = "5"
  #expect(store.preferredLocal("home", for: changed) == nil)
  try Data([1]).write(to: copy.file(in: root))
  #expect(store.preferredLocal("home", for: original) == nil)
}

private func episode(_ id: String, season: String = "1", number: String = "1") -> Clip {
  Clip.with {
    $0.id = id
    $0.path = id + ".mp4"
    $0.libraryID = "anime"
    $0.series = "潮汐来信"
    $0.season = season
    $0.episode = number
    $0.workKey = "work"
    $0.playable = true
  }
}

@Test @MainActor func downloadScopesKeepSelectedVersionAndSkipMissingFiles() {
  let first = episode("first")
  let alternate = episode("alternate")
  var missing = episode("missing", number: "2")
  missing.playable = false
  let third = episode("third", number: "3")
  let next = episode("next", season: "2")
  let episodes = [first, alternate, missing, third, next]
  let picker = DownloadSelection(clip: first, episodes: episodes) { _ in }
  #expect(picker.rows == [first, alternate, third, next])
  #expect(picker.fileOptions.map(\.value) == ["first", "alternate", "third", "next"])
  #expect(picker.fileOptions.last?.title == "第 2 季 · 第 1 集 · next.mp4")
  #expect(picker.selection(for: .current, preferred: alternate, custom: []) == [alternate])
  #expect(picker.selection(for: .season, preferred: alternate, custom: []) == [alternate, third])
  #expect(picker.selection(for: .series, preferred: first, custom: []) == [first, third, next])
  #expect(
    picker.selection(for: .custom, preferred: first, custom: ["third", "missing"]) == [third])
}

@Test func downloadedVersionPrecedesNetworkRecommendation() {
  let files = ["primary", "local"].map {
    Versions.File(
      id: $0, revision: "1", path: $0, technical: "4K", bytes: 100, mbps: 10, playable: true)
  }
  let versions = Versions(versions: files, preferred: nil, recommended: "primary")
  #expect(versions.automaticVersion { $0 == "local" } == "local")
  #expect(versions.automaticVersion { _ in false } == "primary")
  #expect(files[0].summary.contains("4K"))
}

@Test @MainActor func selectingASavedEpisodeShowsOnlyThatFileAndDoesNotWakeOldTasks() throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  var old = episode("old", number: "12")
  old.series = "旧任务"
  old.workKey = "old-work"
  let pending = try store.entry("home", clip: old)
  pending.queued = true
  for index in 1...55 {
    _ = try store.entry("home", clip: episode("other-\(index)", number: String(index)))
  }
  let selected = episode("selected", season: "2", number: "24")
  let alternate = episode("alternate", season: "2", number: "24")
  let picker = DownloadSelection(clip: selected, episodes: [old, alternate]) { _ in }
  #expect(picker.rows == [selected, alternate])
  #expect(picker.selection(for: .current, preferred: old, custom: []) == [selected])
  #expect(picker.selection(for: .series, preferred: old, custom: []) == [selected])
  #expect(picker.selection(for: .custom, preferred: selected, custom: [old.id]).isEmpty)
  let copy = try store.entry("home", clip: selected)
  _ = try store.entry("home", clip: alternate)
  _ = try store.entry("elsewhere", clip: selected)
  copy.size = 2
  copy.received = 2
  copy.playback = try SessionInfo.with {
    $0.session = "saved"
    $0.duration = 24
  }.serializedData()
  try Data([1, 2]).write(to: copy.file(in: root))
  store.persist()
  #expect(DownloadAction.resolve(store, server: "home", item: selected.id) == .saved)
  let before = store.revision
  var flow = DownloadFlow()
  flow.open()
  flow.submit([selected]) { store.enqueue($0, server: "home") }
  flow.closeSelection()
  let batch = try #require(flow.presented)
  #expect(batch.items == [selected.id])
  #expect(store.active == nil && !store.running(pending))
  #expect(store.revision == before && !copy.queued)
  #expect(try store.rows("home", selection: batch.items).map(\.key) == [copy.key])
  #expect(try store.rows("home", selection: [old.id, selected.id]).count == 2)
  #expect(try store.rows("home", selection: ["removed"]).isEmpty)
  #expect(try store.rows("home").count == 50)
  flow.presented = nil
  flow.open()
  flow.closeSelection()
  #expect(flow.presented == nil)
}

@Test @MainActor func offlineHomeRequiresPlayableFilesAndGroupsEpisodesByWork() throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let client = PlaybackClient(address: "home")
  let info = SessionInfo.with {
    $0.session = "local"
    $0.duration = 90
  }
  for number in [1, 2, 3, 4, 5, 6, 7, 8, 10] {
    var clip = episode("id-\(number)", number: String(number))
    if number == 6 { clip.libraryID = "other" }
    if number == 7 { clip.workKey = "remake" }
    let row = try store.entry(number == 8 ? "other-server" : client.address, clip: clip)
    if number != 5 { row.playback = try info.serializedData() }
    row.size = 2
    row.received = number == 3 ? 1 : 2
    if number != 4 { try Data([1, 2]).write(to: row.file(in: root)) }
    if number == 10 {
      row.position = 12
      row.duration = 90
    }
  }
  try store.context.save()
  let works = try store.offlineWorks(client.address)
  #expect(Set(works.map(\.id)) == ["id-10", "id-6", "id-7"])
  let series = try #require(works.first { $0.id == "id-10" })
  #expect(series.episodes.map(\.episode) == ["1", "2", "10"])
  #expect(series.clip.progress.position == 12)
  let owner = ShelfPlayback()
  owner.present(series.clip, localQueue: series.episodes)
  #expect(owner.selection?.localQueue == series.episodes)
  let playback = try #require(
    OfflinePlayback(store: store, client: client, clip: series.clip, native: true))
  #expect(playback.session.position == 12)
  playback.finish()
}

@Test @MainActor func offlineQueueSortsNumericallyAndExcludesOtherWorks() throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let client = PlaybackClient(address: "file:///offline")
  let screen = DownloadsView(client: client, store: store)
  let second = episode("two", number: "2")
  let later = episode("ten", number: "10")
  var other = episode("other")
  other.workKey = "remake"
  let rows = try [later, other, second].map { item in
    let row = try store.entry(client.address, clip: item)
    row.size = 1
    row.received = 1
    try Data([0]).write(to: row.file(in: root))
    return row
  }
  #expect(screen.queue(for: second, from: rows) == [second, later])
  var movie = second
  movie.series = ""
  #expect(screen.queue(for: movie, from: rows) == [movie])
}

#if os(macOS)
  @Test @MainActor func downloadPanelsRenderWithoutAServer() async throws {
    let first = episode("one")
    let episodes = [first, episode("two", number: "2")]
    let client = PlaybackClient(address: "file:///offline")
    for scope in [DownloadSelection.Scope.current, .season, .custom] {
      try await render(
        DownloadSelection(clip: first, episodes: episodes, client: client, scope: scope) { _ in })
    }
    try await render(
      VersionSelector(
        client: client, library: first.libraryID, clip: first, selected: .constant(nil)))
    try await render(DownloadButton(client: client, clip: first, episodes: episodes))
  }
#endif

#if os(macOS)
  @Test @MainActor func compactDownloadPanelsFitNarrowWindows() async throws {
    let client = PlaybackClient(address: "file:///offline")
    let items = (1...12).map { episode("part-\($0)", number: String($0)) }
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    let copy = try store.entry(client.address, clip: items[0])
    copy.size = 1
    copy.received = 1
    try Data([1]).write(to: copy.file(in: root))
    let output = ProcessInfo.processInfo.environment["MYMEDIA_DOWNLOAD_PROOF"]
    for scope in [DownloadSelection.Scope.current, .custom] {
      let panel = DownloadSelection(
        clip: items[0], episodes: items, client: client, scope: scope
      ) { _ in }
      let host = NSHostingView(rootView: panel.frame(width: 380))
      let size = host.fittingSize
      #expect(size.width <= 380)
      #expect(size.height < (scope == .current ? 370 : 560))
      if let output {
        try await render(panel.frame(width: 380), snapshot: output + "/\(scope).png")
      }
    }
    try await render(
      DownloadsView(client: client, store: store).frame(width: 400, height: 340),
      snapshot: output.map { $0 + "/downloads.png" })
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_OFFLINE_MKV"] != nil))
  @MainActor func downloadedMatroskaDecodesWithoutServer() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let id = try #require(env["MYMEDIA_ALT"])
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = try DownloadStore(directory: root)
    let client = PlaybackClient(address: address)
    var clip = episode(id)
    clip.path = "one.mkv"
    let copy = try store.entry(client.address, clip: clip)
    let previous = try copy.file(in: root)
    try Data([0, 1, 2]).write(to: previous)
    copy.size = 3
    copy.received = 3
    #expect(store.localFile(copy) == nil)
    try await store.transfer(copy)
    #expect(!FileManager.default.fileExists(atPath: previous.path))
    let playback = try #require(
      OfflinePlayback(store: store, client: client, clip: clip, native: true))
    defer { playback.finish() }
    #expect(playback.file.pathExtension == "mp4")
    let embedded = try #require(
      playback.session.sidecars.firstIndex(where: { $0.hasSuffix("zho.srt") }))
    #expect(try playback.subtitleWindow(embedded).text(at: 2) == "字幕测试")
    let preview = try #require(await LocalPreview.shared.frame(playback.file, at: 0.5))
    #expect(preview.width > 0 && preview.height > 0)
    let player = AVPlayer(url: playback.file)
    player.isMuted = true
    player.play()
    for _ in 0..<200 where !(player.currentTime().seconds > 0.1) {
      try await Task.sleep(for: .milliseconds(25))
    }
    #expect(player.currentTime().seconds > 0.1)
    player.pause()
  }
#endif

@Test @MainActor func offlineQueueIgnoresPageAndSearchBoundaries() throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let client = PlaybackClient(address: "home")
  let screen = DownloadsView(client: client, store: store)
  let first = episode("1")
  for number in 1...105 {
    let clip = episode(String(number), number: String(number))
    let row = try store.entry("home", clip: clip)
    row.size = 1
    row.received = 1
    try Data([1]).write(to: row.file(in: root))
  }
  let page = try store.rows("home", offset: 50)
  #expect(page.count == 50)
  let queue = screen.queue(for: first, from: page)
  #expect(queue.map(\.id) == (1...105).map(String.init))
  #expect(screen.queue(for: first, from: []).count == 105)
}

@Test @MainActor func smartQueueRespectsSeasonGapsVersionsAndWatchedState() {
  let first = episode("1")
  var watched = episode("2", number: "2")
  watched.progress.watched = true
  let third = episode("3", number: "3")
  let rows = [
    episode("other", season: "2", number: "2"), watched, third,
    episode("alt", number: "3"), episode("5", number: "5"),
  ]
  #expect(DownloadStore.upcoming(after: first, rows: rows, count: 5) == [third])
  #expect(DownloadStore.upcoming(after: first, rows: rows, count: 0).isEmpty)
  #expect(DownloadStore.upcoming(after: first, rows: rows, count: 1).isEmpty)
}

@Test @MainActor func downloadRangeRejectsStaleOffsetsAndProtectsPlayingCopies() throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let row = try store.entry("home", clip: episode("1"))
  let file = try row.file(in: root)
  try Data().write(to: file)
  row.size = 4
  row.tag = "\"version\""
  row.queued = true
  func response(_ start: Int) throws -> HTTPURLResponse {
    try #require(
      HTTPURLResponse(
        url: file, statusCode: 206, httpVersion: nil,
        headerFields: ["ETag": "\"version\"", "Content-Range": "bytes \(start)-\(start+1)/4"]))
  }
  try store.commitRange(row, bytes: Data([1, 2]), response: response(0))
  #expect(throws: URLError.self) {
    try store.commitRange(row, bytes: Data([1, 2]), response: response(0))
  }
  #expect(row.received == 2 && row.queued)
  try store.commitRange(row, bytes: Data([3, 4]), response: response(2))
  #expect(try Data(contentsOf: file) == Data([1, 2, 3, 4]))
  #expect(!row.queued && !store.removable(row))
  row.watched = true
  #expect(store.removable(row))
  store.playing[row.key] = 1
  #expect(!store.removable(row))
}

@Test @MainActor func backgroundRangesOnlyPublishTheContiguousPrefix() throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let row = try store.entry("home", clip: episode("1"))
  let file = try row.file(in: root)
  row.size = 5
  row.tag = "\"v\""
  row.queued = true
  try Data([0, 0, 0, 0, 0, 0]).write(to: file)
  let requests = MediaTransfer.ranges(
    url: file, tag: row.tag, remaining: (0, row.size), block: 2, limit: 128)
  #expect(
    requests.compactMap { $0.value(forHTTPHeaderField: "Range") } == [
      "bytes=0-1", "bytes=2-3", "bytes=4-4",
    ])
  for index in [2, 0, 1] {
    let header = try #require(requests[index].value(forHTTPHeaderField: "Range"))
    let response = try #require(
      HTTPURLResponse(
        url: file, statusCode: 206, httpVersion: nil,
        headerFields: ["ETag": row.tag, "Content-Range": "bytes " + header.dropFirst(6) + "/5"]))
    try store.commitRange(
      row, bytes: Data([[1, 2], [3, 4], [5]][index]), response: response, offset: Int64(index * 2))
    if index == 2 { #expect(row.received == 0 && !row.ready) }
    if index == 0 { #expect(row.received == 2 && row.queued) }
  }
  #expect(row.ready && !row.queued)
  #expect(try Data(contentsOf: file) == Data([1, 2, 3, 4, 5]))
}
