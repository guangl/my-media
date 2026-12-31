import Foundation
import MyMediaAPI

struct EpisodeIndex {
  enum Status: String, CaseIterable {
    case all = "全部"
    case new = "未开始"
    case playing = "在看"
    case watched = "已看"

    func includes(_ row: Clip) -> Bool {
      switch self {
      case .all: true
      case .new: row.itemViewingStatus == .unwatched
      case .playing: row.itemViewingStatus == .watching
      case .watched: row.itemViewingStatus == .finished
      }
    }
  }

  let seasons: [EpisodeSection]

  init(_ rows: [Clip], current: Clip) {
    let matching = rows.filter {
      !$0.id.isEmpty && $0.libraryID == current.libraryID && $0.series == current.series
        && $0.workKey == current.workKey
    }
    seasons = EpisodeSection.group(matching).map {
      EpisodeSection(id: $0.id, items: $0.representatives(currentID: current.id))
    }
  }

  static func load(
    catalog: CatalogClient, current: Clip, episodes: [Clip], window: EpisodeWindow
  ) async throws -> Self {
    // A cached strip without season totals may be just one page of a longer series.
    if !window.seasons.isEmpty && window.previous.isEmpty && window.following.isEmpty {
      let local = Self(episodes, current: current)
      let counts = Dictionary(uniqueKeysWithValues: local.seasons.map { ($0.id, $0.items.count) })
      if counts.count == window.seasons.count,
        window.seasons.allSatisfy({ counts[$0.season] == Int($0.count) })
      {
        return local
      }
    }
    let result = try await EpisodeSection.load(
      library: current.libraryID, clip: current, compact: true, fetch: catalog.fetch)
    let index = Self(result.rows, current: current)
    // Another device may change the last-played order between two cursor reads.
    // Keep the retry action available instead of reporting an incomplete search.
    let counts = Dictionary(uniqueKeysWithValues: index.seasons.map { ($0.id, $0.items.count) })
    guard window.seasons.allSatisfy({ counts[$0.season, default: 0] >= Int($0.count) })
    else { throw URLError(.badServerResponse) }
    return index
  }

  func uniqueMatch(query: String, status: Status) -> Clip? {
    guard !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
    let matches = results(query: query, status: status)
    guard matches.count == 1, matches[0].items.count == 1 else { return nil }
    return matches[0].items.first
  }

  func results(query: String, status: Status) -> [EpisodeSection] {
    let text = query.trimmingCharacters(in: .whitespacesAndNewlines)
    if text.isEmpty && status == .all { return seasons }
    let number = EpisodeNumber(text)
    return seasons.compactMap { season in
      if let target = number?.season, target != Int(season.id) { return nil }
      let items = season.items.filter { row in
        guard status.includes(row) else { return false }
        if let number { return number.episode == Int(row.episode) }
        return text.isEmpty || row.episodeCaption.localizedStandardContains(text)
      }
      return items.isEmpty ? nil : EpisodeSection(id: season.id, items: items)
    }
  }
}
