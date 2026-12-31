import Testing

@testable import MyMediaKit

@Test func playlistSearchOnlyAddsUniquePlayableFilesWithinCapacity() {
  var draft = Playlist.new()
  var clip = Clip()
  clip.id = "unavailable"
  let unavailable = draft.addPlayable(clip)
  clip.playable = true
  clip.id = ""
  let empty = draft.addPlayable(clip)
  clip.id = "first"
  let added = draft.addPlayable(clip)
  let duplicate = draft.addPlayable(clip)
  #expect(!unavailable && !empty && added && !duplicate && draft.items == ["first"])
  draft.items = (0..<Playlist.itemLimit).map(String.init)
  let full = draft.addPlayable(clip)
  #expect(!full && draft.items.count == Playlist.itemLimit)
}

@Test func playlistSortUsesSeriesAndNumericSeasonEpisodeWithStableVersions() {
  let clips = [
    "finale": Clip.with {
      $0.series = "Trip 2"
      $0.title = "A"
      $0.season = "10"
      $0.episode = "1"
    },
    "movie": Clip.with { $0.title = "Trip 10" },
    "later": Clip.with {
      $0.series = "Trip 2"
      $0.season = "2"
      $0.episode = "10"
    },
    "first": Clip.with {
      $0.series = "Trip 2"
      $0.title = "Z"
      $0.season = "2"
      $0.episode = "2"
    },
    "version": Clip.with {
      $0.series = "Trip 2"
      $0.season = "2"
      $0.episode = "02"
    },
  ]
  var list = Playlist.new(["finale", "offline", "movie", "later", "first", "version"])
  list.title = "周末"
  list.coverID = "offline"
  list.currentID = "later"
  list.pinned = true
  list.revision = 9
  let original = list
  var order = PlaylistOrder()
  order.apply(.title, to: &list, clips: clips)
  var expected = original
  expected.items = ["first", "offline", "version", "later", "finale", "movie"]
  #expect(list == expected)
  order.apply(.title, to: &list, clips: clips)
  #expect(order.previous == original.items)
  order.undo(in: &list)
  #expect(list == original)
  #expect(order.previous == nil)
}

@Test func playlistUnwatchedKeepsInProgressAndManualOrderWithinGroups() {
  let clips = [
    "done": Clip.with { $0.progress.watched = true },
    "new": Clip(),
    "again": Clip.with { $0.progress.watched = true },
    "started": Clip.with { $0.progress.position = 120 },
  ]
  var list = Playlist.new(["done", "new", "again", "offline", "started"])
  var order = PlaylistOrder()
  order.change(&list) { $0.shift("started", by: -3) }
  let manual = list
  order.apply(.unwatched, to: &list, clips: clips)
  #expect(list.items == ["started", "new", "done", "offline", "again"])
  order.undo(in: &list)
  #expect(list == manual)
}

@Test func playlistUndoAndOriginalOrderPreserveLaterAdditionsAndRemovals() {
  var list = Playlist.new(["a", "b", "c", "d"])
  let original = list.items
  var order = PlaylistOrder()
  order.apply(.reverse, to: &list, clips: [:])
  #expect(list.items == ["d", "c", "b", "a"])
  list.removeItems(["b"])
  list = list.appending(["e", "e"])
  order.undo(in: &list)
  #expect(list.items == ["a", "c", "d", "e"])
  order.change(&list) { $0.shift("e", by: -1) }
  order.undo(in: &list)
  #expect(list.items == ["a", "c", "d", "e"])
  order.apply(.reverse, to: &list, clips: [:])
  order.apply(.original(original), to: &list, clips: [:])
  #expect(list.items == ["e", "a", "c", "d"])
  order.undo(in: &list)
  order.undo(in: &list)
  #expect(list.items == ["e", "d", "c", "a"])
}

@Test func playlistOrderIgnoresEmptyOrUnresolvedMetadata() {
  var order = PlaylistOrder()
  for ids in [[], ["a"], ["a", "b"]] {
    var list = Playlist.new(ids)
    order.apply(.title, to: &list, clips: [:])
    order.apply(.unwatched, to: &list, clips: [:])
    #expect(order.previous == nil)
    #expect(list.items == ids)
  }
}
