import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

private func playlistEpisode(_ number: Int, _ title: String) -> Clip {
  var clip = Clip()
  clip.id = "episode-\(number)"
  clip.series = "群星之间"
  clip.title = "Orbit"
  clip.season = "1"
  clip.episode = String(number)
  clip.fields = [
    .with {
      $0.key = "episodeTitle"
      $0.value = title
    }
  ]
  clip.playable = true
  return clip
}

@Test func playlistSearchCombinesTitleEpisodeAndViewingState() {
  var finished = playlistEpisode(2, "重逢")
  finished.progress.watched = true
  finished.progress.position = 600
  var watching = playlistEpisode(12, "重逢之后")
  watching.progress.position = 150
  let unseen = playlistEpisode(22, "归途")
  let clips = [finished, watching, unseen]
  var list = Playlist.new(clips.map(\.id))
  list.currentID = watching.id
  let all = PlaylistFilter(query: "\n  ").results(clips, list: list)
  #expect(all.rows == clips)
  #expect(all.start == watching)
  #expect(all.playTitle == list.playTitle(watching))
  let search = PlaylistFilter(query: "  orbit  重逢  ").results(clips, list: list)
  #expect(search.queue == [finished, watching])
  #expect(search.start == finished)
  #expect(search.playTitle == "播放筛选结果 · 2 项")
  let combined = PlaylistFilter(query: "群星 02", status: .finished)
  #expect(combined.results(clips, list: list).rows == [finished])
  #expect(PlaylistFilter(query: "第12集").results(clips, list: list).rows == [watching])
  let spaced = PlaylistFilter(query: "群星 S1 E12")
  #expect(spaced.results(clips, list: list).queue == [watching])
  let ongoing = PlaylistFilter(query: "重逢", status: .watching)
  #expect(ongoing.results(clips, list: list).rows == [watching])
  #expect(PlaylistFilter(query: "不存在").results(clips, list: list).start == nil)
}

@Test @MainActor func filteredPlaylistKeepsManualOrderAndSkipsUnavailableRows() throws {
  let first = playlistEpisode(12, "光年之外")
  let second = playlistEpisode(4, "星图")
  var unavailable = playlistEpisode(3, "破晓")
  unavailable.playable = false
  var watching = playlistEpisode(8, "漫游")
  watching.progress.position = 42
  var finished = playlistEpisode(5, "故乡")
  finished.progress.watched = true
  let clips = [unavailable, first, watching, finished, second]
  var list = Playlist.new(clips.map(\.id))
  list.currentID = second.id
  let results = PlaylistFilter(status: .unwatched).results(clips, list: list)
  #expect(results.rows == [unavailable, first, second])
  #expect(results.queue == [first, second])
  #expect(results.playTitle == "只播未看 · 2 项")
  let start = try #require(results.start)
  #expect(start == first)
  let store = ShelfStore(client: PlaybackClient(address: "file:///offline-" + UUID().uuidString))
  let detail = PlaylistDetail(store: store, list: list, clips: clips, loading: false)
  let screen = detail.player(start, queue: results.queue)
  #expect(screen.queue == [first, second])
  #expect(screen.completionAction(mode: "next") == .next(second))
  #expect(list.currentID == second.id && list.items == clips.map(\.id))
  list.currentID = unavailable.id
  #expect(PlaylistFilter().results(clips, list: list).start == first)
  let missing = PlaylistFilter(query: "破晓").results(clips, list: list)
  #expect(missing.queue.isEmpty && missing.start == nil && missing.rows == [unavailable])
}

@Test @MainActor func singleEpisodePlaylistFilterStaysWithinTheResult() async throws {
  let only = playlistEpisode(8, "漫游")
  let clips = [playlistEpisode(7, "启航"), only, playlistEpisode(9, "着陆")]
  let list = Playlist.new(clips.map(\.id))
  let results = PlaylistFilter(query: "S01E08").results(clips, list: list)
  let store = ShelfStore(client: PlaybackClient(address: "file:///offline-" + UUID().uuidString))
  let detail = PlaylistDetail(store: store, list: list, clips: clips, loading: false)
  let screen = detail.player(try #require(results.start), queue: results.queue)
  #expect(!screen.paged && screen.playlistID == list.id)
  await screen.loadNeighbors()
  #expect(screen.queue == [only])
  #expect(!screen.hasQueueChoices && screen.continuousNext == nil)
}

#if os(macOS)
  @Test @MainActor func playlistFilterRendersAvailableMissingAndEmptyResults() async throws {
    let store = ShelfStore(client: PlaybackClient(address: "file:///offline-" + UUID().uuidString))
    var missing = playlistEpisode(2, "破晓")
    missing.playable = false
    let clips = [playlistEpisode(1, "星图"), missing, playlistEpisode(3, "重逢")]
    var list = Playlist.new(clips.map(\.id))
    list.title = "周末放映"
    for query in ["群星", "破晓", "未收录"] {
      let detail = PlaylistDetail(
        store: store, list: list, clips: clips, loading: false,
        filter: PlaylistFilter(query: query, status: .unwatched))
      let snapshot = ProcessInfo.processInfo.environment["MYMEDIA_PLAYLIST_SNAPSHOT"]
      try await render(
        NavigationStack { detail }, snapshot: query == "群星" ? snapshot : nil)
    }
    #expect(store.pending.isEmpty)
  }
#endif
