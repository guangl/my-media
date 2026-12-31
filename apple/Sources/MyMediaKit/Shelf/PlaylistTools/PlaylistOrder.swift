import Foundation

struct PlaylistOrder {
  enum Method {
    case title, unwatched, reverse
    case original([String])
  }

  private(set) var previous: [String]?

  mutating func change(_ draft: inout Playlist, _ move: (inout Playlist) -> Void) {
    let before = draft.items
    move(&draft)
    if draft.items != before { previous = before }
  }

  mutating func apply(_ method: Method, to draft: inout Playlist, clips: [String: Clip]) {
    change(&draft) { list in
      switch method {
      case .reverse:
        list.items.reverse()
      case .original(let ids):
        list.items = Self.restoring(ids, in: list.items)
      case .title, .unwatched:
        // Offline entries without metadata stay at the exact positions chosen by the user.
        let known = list.items.enumerated().compactMap { index, id in
          clips[id].map { (index: index, id: id, clip: $0) }
        }
        let sorted = known.sorted { left, right in
          if case .unwatched = method {
            return !left.clip.progress.watched && right.clip.progress.watched
          }
          return Self.precedes(left.clip, right.clip)
        }
        for (slot, entry) in zip(known, sorted) {
          list.items[slot.index] = entry.id
        }
      }
    }
  }

  mutating func undo(in draft: inout Playlist) {
    guard let previous else { return }
    draft.items = Self.restoring(previous, in: draft.items)
    self.previous = nil
  }

  // A reorder can be followed by removals and additions. Only restore shared members.
  private static func restoring(_ reference: [String], in current: [String]) -> [String] {
    let remaining = Set(current)
    let original = Set(reference)
    var ordered = reference.filter { remaining.contains($0) }.makeIterator()
    return current.map { original.contains($0) ? ordered.next() ?? $0 : $0 }
  }

  private static func precedes(_ left: Clip, _ right: Clip) -> Bool {
    let leftName = left.series.isEmpty ? left.title : left.series
    let rightName = right.series.isEmpty ? right.title : right.series
    if leftName != rightName {
      let comparison = leftName.localizedStandardCompare(rightName)
      if comparison != .orderedSame { return comparison == .orderedAscending }
    }
    let season = left.season.compare(right.season, options: .numeric)
    if season != .orderedSame { return season == .orderedAscending }
    return left.episode.compare(right.episode, options: .numeric) == .orderedAscending
  }
}
