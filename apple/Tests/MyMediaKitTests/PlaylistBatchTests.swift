import Foundation
import MyMediaAPI
import SwiftUI
import Testing

@testable import MyMediaKit

@MainActor
struct PlaylistBatchTests {
  private func episode(_ number: Int, season: Int = 1) -> Clip {
    .with {
      $0.id = "\(season)-\(number)"
      $0.libraryID = "library"
      $0.libraryKind = "series"
      $0.workKey = "one"
      $0.series = "远行"
      $0.episode = String(number)
      $0.season = String(season)
      $0.playable = true
    }
  }

  @Test func batchScopesAreAvailableBeforeTheNextEpisodeWindowLoads() {
    let source = episode(9)
    let store = ShelfStore(client: PlaybackClient(address: "file:///playlist-\(UUID())"))
    let selection = PlaylistSelection(item: source, episodes: [source])
    let view = PlaylistDestination(store: store, selection: selection, source: source)
    #expect(view.scopeOptions.map(\.0) == [.current, .season, .series])
  }

  @Test func aBatchKeepsTheChosenVersionAndSkipsUnavailableOrUnrelatedRows() {
    let source = episode(1)
    var alternate = source
    alternate.id = "alternative"
    var missing = episode(2)
    missing.playable = false
    var foreign = episode(3)
    foreign.libraryID = "other"
    var sequel = episode(4)
    sequel.workKey = "two"
    var series = episode(5)
    series.series = "归来"
    var invalid = episode(6)
    invalid.id = ""
    let last = episode(1, season: 2)
    let batch = PlaylistBatch(
      source: source,
      episodes: [alternate, source, missing, foreign, sequel, series, invalid, last, last])
    #expect(batch.items(nil) == [source.id, last.id])
    #expect(batch.season("2").items(nil) == [last.id])
    #expect(batch.items([last.id, source.id, alternate.id]) == [source.id, last.id])
    #expect(batch.items([]).isEmpty)
    let changed = PlaylistBatch(source: source, episodes: [alternate])
    #expect(changed.items(nil) == [alternate.id])
    #expect(changed.remaining == nil)
  }

  @Test func pagedSelectionsKeepEpisodeOrderAndOnlyAppendNewItems() async throws {
    let source = episode(10)
    var first = episode(2)
    first.progress.watched = true
    var partial = episode(9)
    partial.progress.position = 20
    let last = episode(1, season: 2)
    let catalog = CatalogClient { [first, partial] request in
      #expect(["", "page-2"].contains(request.after))
      #expect(request.includeProgress && request.displayOnly && request.episodeIndex)
      #expect(request.criteria.isEmpty)
      return .with {
        $0.items = request.after.isEmpty ? [last, source] : [partial, first]
        $0.next = request.after.isEmpty ? "page-2" : ""
      }
    }
    let rows = try await EpisodeSection.index(for: source, season: nil, fetch: catalog.fetch)
    let batch = PlaylistBatch(source: source, episodes: rows)
    #expect(batch.items(batch.remaining) == [source.id, last.id])
    #expect(batch.items(batch.unfinished) == [partial.id, source.id, last.id])
    #expect(batch.season("1").remaining == [source.id])
    #expect(batch.options.map(\.value) == [first.id, partial.id, source.id, last.id])
    #expect(batch.options.first?.title.contains("已看") == true)
    var list = Playlist.new([partial.id])
    list.title = "周末"
    list.coverID = partial.id
    list.currentID = partial.id
    var saved: Playlist?
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let store = ShelfStore(client: PlaybackClient(address: "file:///batch"), storage: defaults) {
      if $0.action == "save" { saved = $0.playlist }
      return .with { $0.playlists = [saved ?? list] }
    }
    _ = await store.addToPlaylist(list, items: batch.items(batch.unfinished))
    #expect(saved?.items == [partial.id, source.id, last.id])
    #expect(saved?.currentID == list.currentID && saved?.coverID == list.coverID)
  }

  #if os(macOS)
    @Test func batchPickerFitsNarrowPanelsAndOffersRecoveryFromEmptySelection() async throws {
      let source = episode(2)
      let batch = PlaylistBatch(source: source, episodes: (1...12).map { episode($0) })
      try await render(
        VStack(spacing: 24) {
          PlaylistBatchPicker(batch: batch, selected: .constant(batch.remaining))
          Divider()
          PlaylistBatchPicker(batch: batch, selected: .constant([]))
        }.padding().frame(width: 320),
        snapshot: ProcessInfo.processInfo.environment["MYMEDIA_PLAYLIST_BATCH_PROOF"])
    }
  #endif
}
