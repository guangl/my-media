import Foundation
import MyMediaAPI
import SwiftData
import SwiftProtobuf
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import SwiftUI
#endif

@Test @MainActor func downloadedReplayAdoptsLaterViewingAfterRestart() async throws {
  let name = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: name))
  let root = FileManager.default.temporaryDirectory.appending(path: name)
  defer {
    defaults.removePersistentDomain(forName: name)
    try? FileManager.default.removeItem(at: root)
  }
  var clip = Clip()
  clip.id = "episode"
  clip.path = "episode.mp4"
  let address = "file:///no-service"
  let journal = ProgressJournal(storage: defaults)
  let marks = OfflineMarks(storage: defaults)
  var request = WatchRequest()
  request.itemID = clip.id
  request.session = "mac"
  request.position = 4800
  journal.record(request, for: address)
  do {
    let store = try DownloadStore(directory: root)
    let row = try store.entry(address, clip: clip)
    try saveDownloadedEpisode(row, in: store, position: request.position)
    clip.progress.position = 3600
    try await store.refreshPositions(address, journal: journal, marks: marks) { _ in
      Issue.record("Pending local progress must not be overwritten")
      return [clip]
    }
    #expect(row.position == 4800)
    await journal.replay(address) { sample in #expect(sample.position == 4800) }
    try await store.refreshPositions(address, journal: journal, marks: marks) { ids in
      #expect(ids == [clip.id])
      return [clip]
    }
    #expect(row.position == 3600)
  }
  let reopened = try DownloadStore(directory: root)
  let client = PlaybackClient(address: address)
  let local = try #require(
    OfflinePlayback(store: reopened, client: client, clip: clip, native: true))
  #expect(local.session.position == 3600)
  #expect(local.copy.playbackClip?.progress.position == local.session.position)
  #expect(local.copy.playbackClip?.progress.duration == local.session.duration)
  local.finish()
  try await reopened.refreshPositions(address, journal: journal, marks: marks) { _ in
    local.copy.position = 3900
    reopened.persist()
    return [clip]
  }
  #expect(local.copy.position == 3900)
}

@Test @MainActor func completedCopyChecksOnlyItsOwnLatestPositionBeforePlayback() async throws {
  let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let store = try DownloadStore(directory: root)
  let server = "file:///offline-" + UUID().uuidString
  var episode = Clip()
  episode.id = "four"
  episode.path = "four.mp4"
  let copy = try store.entry(server, clip: episode)
  try saveDownloadedEpisode(copy, in: store, position: 836)
  var other = episode
  other.id = "five"
  other.path = "five.mp4"
  let untouched = try store.entry(server, clip: other)
  try saveDownloadedEpisode(untouched, in: store, position: 10)
  episode.progress.position = 976
  try await store.refreshPositions(server, item: episode.id) { ids in
    #expect(ids == [episode.id])
    return [episode]
  }
  #expect(copy.playbackClip?.progress.position == 976 && untouched.position == 10)
  let local = try #require(
    OfflinePlayback(
      store: store, client: PlaybackClient(address: server), clip: episode, native: true))
  #expect(local.session.position == 976)
  try await store.refreshPositions(server, item: episode.id) { _ in
    Issue.record("Active playback owns its clock")
    return []
  }
  local.finish()
  try? await store.refreshPositions(server, item: episode.id) { _ in throw URLError(.timedOut) }
  #expect(copy.position == 976)
}

@MainActor private func saveDownloadedEpisode(
  _ row: OfflineCopy, in store: DownloadStore, position: Double
) throws {
  row.size = 1
  row.received = 1
  row.position = position
  row.duration = 6000
  try Data([1]).write(to: row.file(in: store.directory))
  var info = SessionInfo()
  info.duration = row.duration
  info.session = "download"
  row.playback = try info.serializedData()
  try store.context.save()
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PHASE"] != nil))
  @MainActor func offlineClientProcess() async throws {
    let env = ProcessInfo.processInfo.environment
    let root = URL(fileURLWithPath: try #require(env["MYMEDIA_SANDBOX"]))
    let phase = try #require(env["MYMEDIA_PHASE"])
    let address = try #require(env["MYMEDIA_ENDPOINT"])
    let suite = try #require(env["MYMEDIA_SUITE"])
    let ids = try #require(env["MYMEDIA_QUEUE"]).components(separatedBy: ",")
    try #require(ids.count == 3 && URL(string: address)?.host == "127.0.0.1")
    let defaults = try #require(UserDefaults(suiteName: suite))
    let fixture = try OfflineFixture(
      client: PlaybackClient(address: address), ids: ids,
      downloads: DownloadStore(directory: root.appending(path: "downloads"), chunk: 4096),
      cache: LibraryMirror(directory: root.appending(path: "mirror")), defaults: defaults)
    switch phase {
    case "online": try await fixture.prepare()
    case "offline": try await fixture.disconnect()
    case "reconnect": try await fixture.reconnect()
    default: throw URLError(.badURL)
    }
    defaults.synchronize()
    UserDefaults.standard.synchronize()
    try Data("ok".utf8).write(to: root.appending(component: phase))
  }

  @MainActor private struct OfflineFixture {
    let client: PlaybackClient
    let ids: [String]
    let downloads: DownloadStore
    let cache: LibraryMirror
    let defaults: UserDefaults
    var server: String { client.address }

    func prepare() async throws {
      let shelf = ShelfStore(client: client, storage: defaults)
      var playlist = Playlist.new(ids)
      playlist.title = "正篇、OVA、剧场版"
      await shelf.change("save", list: playlist)
      let list = try #require(shelf.data.playlists.first)
      #expect(list.items == ids)
      let clips = try await client.clips(list.items)
      #expect(clips.map(\.id) == ids)
      try await cache.sync(server, limit: 1 << 20)
      #expect(try await cache.status(server).count == 3)
      // Hold the worker so each partial checkpoint is deterministic.
      downloads.retryLater(server, delay: .seconds(120))
      downloads.enqueue(clips, server: server)
      for (index, clip) in clips.enumerated() {
        let copy = try #require(try downloads.lookup(server, item: clip.id))
        #expect(copy.queued)
        try await downloads.transfer(copy, limit: index == 0 ? .max : 1)
        #expect(index == 0 ? copy.ready : copy.received == 4096 && !copy.ready)
      }
    }

    func disconnect() async throws {
      let rows = try await cache.page(server, query: "Orbit", offset: 0)
      try #require(rows.count == 3)
      let first = try #require(rows.first { $0.id == ids.first })
      for clip in rows {
        let play = OfflinePlayback(store: downloads, client: client, clip: clip, native: true)
        #expect((play != nil) == (clip.id == first.id))
        play?.finish()
      }
      let player = PlayerModel(client: client, downloads: downloads)
      await player.open(first, preload: true)
      defer { player.close() }
      try #require(player.offline != nil)
      player.setVolume(0)
      player.pause(false)
      for _ in 0..<150 where player.current < 0.6 {
        player.tick()
        try await Task.sleep(for: .milliseconds(25))
      }
      player.pause(true)
      try #require(player.current > 0.4)
      #expect(ProgressJournal.shared.pending(server).count == 1)
      defaults.set(player.offline?.copy.position, forKey: "position")
      try await rejectManagement(first, rows)
      try await queueEdits(first)
    }

    func rejectManagement(_ first: Clip, _ rows: [Clip]) async throws {
      let delete = DeletionFlow()
      delete.begin(first)
      await delete.perform(client: client, clip: first, episodes: rows) {
        Issue.record("No disconnected deletion should succeed")
      }
      #expect(delete.plan == nil && !delete.message.isEmpty)
      let rpc = try SystemRPC(server)
      var scan = Mymedia_V1_ManageTaskRequest()
      scan.action = "scan"
      scan.id = first.libraryID
      if (try? await rpc.manageTask(request: scan)) != nil {
        Issue.record("Disconnected scan must not succeed")
      }
    }

    func queueEdits(_ first: Clip) async throws {
      let shelf = ShelfStore(client: client, storage: defaults)
      var list = try #require(shelf.data.playlists.first)
      list.title = "本机"
      await shelf.change("favorite", favorite: .work(first))
      await shelf.change("save", list: list)
      #expect(shelf.pending.count == 2)
    }

    func reconnect() async throws {
      let clips = try await client.clips(ids)
      try #require(clips.map(\.id) == ids)
      let position = defaults.double(forKey: "position")
      let local = try #require(
        OfflinePlayback(store: downloads, client: client, clip: clips[0], native: true))
      #expect(local.session.position == position && position > 0)
      local.finish()
      #expect(try await cache.page(server, query: "Orbit", offset: 0).count == 3)
      try await interruptedReplay()
      try await resumeTransfers(clips)
      try await cache.clear(server)
      #expect(try await cache.status(server).count == 0)
      #expect(try downloads.rows(server).filter { downloads.localFile($0) != nil }.count == 2)
      let progress = ProgressJournal.shared
      #expect(progress.pending(server).count == 1)
      await progress.flush(client)
      #expect(progress.pending(server).isEmpty)
      UserDefaults.standard.removeObject(forKey: "MyMedia.pending." + server)
      let resume = try await client.records("resume", item: ids[0])
      #expect(abs((resume.records.first?.position ?? 0) - position) < 0.01)
      let shelf = ShelfStore(client: client, storage: defaults)
      #expect(shelf.pending.map(\.action) == ["favorite", "save"])
      await shelf.sync()
      #expect(shelf.conflict && shelf.pending.count == 1)
      await shelf.resolve(duplicate: true)
      #expect(!shelf.conflict && shelf.pending.isEmpty && shelf.data.favorites.count == 1)
      #expect(shelf.data.playlists.count == 2)
      let list = try #require(shelf.data.playlists.first { $0.title == "远端" })
      try await playThrough(list, clips: clips)
    }

    func interruptedReplay() async throws {
      let original = try await cache.status(server).cursor
      let address = server
      do {
        try await cache.sync(server, limit: 1 << 20) { cursor in
          guard cursor == original else { throw URLError(.networkConnectionLost) }
          var request = Mymedia_V1_LibraryChangesRequest()
          request.cursor = cursor
          let page = try await SystemRPC(address).libraryChanges(request: request)
          #expect(page.more && !page.reset)
          return page
        }
        Issue.record("Expected an interruption after the first batch")
      } catch URLError.networkConnectionLost {}
      let partial = try await cache.status(server)
      #expect(partial.cursor != original && partial.count < 67 && partial.count > 3)
      try await cache.sync(server, limit: 1 << 20)
      try await cache.sync(server, limit: 1 << 20)
      let first = try await cache.page(server, query: "OfflineDelta", offset: 0)
      let last = try await cache.page(server, query: "OfflineDelta", offset: 50)
      #expect(Set((first.prefix(50) + last).map(\.id)).count == 64)
      #expect(try await cache.status(server).count == 67)
    }

    func resumeTransfers(_ clips: [Clip]) async throws {
      for index in 1...2 {
        let row = try #require(try downloads.lookup(server, item: clips[index].id))
        #expect(row.queued && row.received == 4096)
        let old = row.tag
        try await downloads.transfer(row, limit: 1)
        #expect((old == row.tag) == (index == 1))
        #expect(row.received == (index == 1 ? 8192 : 4096))
      }
      downloads.resumeQueue()
      for _ in 0..<300 where downloads.active != nil {
        try await Task.sleep(for: .milliseconds(50))
      }
      for clip in clips {
        let row = try #require(try downloads.lookup(server, item: clip.id))
        let url = try #require(downloads.localFile(row))
        #expect(try Data(contentsOf: url) == Data(contentsOf: URL(fileURLWithPath: clip.path)))
      }
      let row = try #require(try downloads.lookup(server, item: ids[2]))
      try downloads.remove(row)
      #expect(FileManager.default.fileExists(atPath: clips[2].path))
    }

    func playThrough(_ list: Playlist, clips: [Clip]) async throws {
      let screen = PlayerScreen(
        client: client, clip: clips[0], episodes: clips, mode: "auto", fromStart: true,
        playlistID: list.id)
      let host = NSHostingView(rootView: screen)
      let keys = [
        "MyMedia.shelf." + server, "MyMedia.shelf." + server + ".queue",
        "MyMedia.pending." + server,
      ]
      let previous = keys.map { UserDefaults.standard.object(forKey: $0) }
      defer {
        for (key, value) in zip(keys, previous) { UserDefaults.standard.set(value, forKey: key) }
      }
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 800, height: 600), styleMask: .borderless,
        backing: .buffered, defer: false)
      // Playback dismisses its window at the end of the queue. ARC owns this test host.
      window.isReleasedWhenClosed = false
      window.contentView = host
      defer { window.contentView = nil }
      host.layoutSubtreeIfNeeded()
      for _ in 0..<100 {
        try await Task.sleep(for: .milliseconds(250))
        let history = try await client.records("history")
        if history.records.prefix(3).map(\.itemID) == Array(ids.reversed()),
          history.records.first?.watched == true
        {
          let shelf = try await client.shelf(.with { $0.action = "list" })
          #expect(shelf.playlists.first { $0.id == list.id }?.currentID == ids.last)
          return
        }
      }
      let history = try await client.records("history")
      Issue.record("Expected \(ids), observed \(history.records.map(\.itemID))")
    }
  }
#endif
