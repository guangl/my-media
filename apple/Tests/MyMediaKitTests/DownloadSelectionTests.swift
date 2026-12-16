import Foundation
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
