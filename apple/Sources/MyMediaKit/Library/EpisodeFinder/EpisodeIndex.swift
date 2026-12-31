import Foundation
import MyMediaAPI

/// One row per logical episode. The playback rail keeps all versions and its own paging anchors.
struct EpisodeIndex {
  let current: Clip
  let season: String
  let local: [Clip]
  let incomplete: Bool

  init(current: Clip, season: String, episodes: [Clip], totals: [EpisodeWindow.Season]) {
    self.current = current
    self.season = season
    let rows = episodes.filter { $0.season == season && $0.isEpisode(of: current) }
    let visible = EpisodeSection(id: season, items: rows).representatives(currentID: current.id)
    local = visible
    incomplete = totals.contains { $0.season == season && Int($0.count) > visible.count }
  }

  func load(
    fetch: (CatalogClient.Request) async throws -> CatalogClient.Page
  ) async throws -> [Clip] {
    guard incomplete else { return local }
    let rows = try await EpisodeSection.index(for: current, season: season, fetch: fetch)
    guard !rows.isEmpty else { throw URLError(.badServerResponse) }
    return EpisodeSection(id: season, items: rows).representatives(currentID: current.id)
  }

  enum Status: String, CaseIterable {
    case all = "全部"
    case unfinished = "未看完"
    case watched = "已看"
  }

  static func matches(_ rows: [Clip], query: String, status: Status) -> [Clip] {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    let digits = term.folding(options: .widthInsensitive, locale: .current)
      .replacingOccurrences(of: " ", with: "")
      .trimmingCharacters(in: CharacterSet(charactersIn: "第集Ee"))
    let number = UInt(digits)
    return rows.filter { row in
      if status == .unfinished && row.progress.watched { return false }
      if status == .watched && !row.progress.watched { return false }
      if term.isEmpty { return true }
      if let number { return UInt(row.episode) == number }
      return row.episodeCaption.localizedStandardContains(term)
    }
  }

  static func offlineTarget(_ copy: Clip, for row: Clip, after error: URLError) -> Clip? {
    guard
      [
        .timedOut, .cannotFindHost, .cannotConnectToHost, .networkConnectionLost,
        .dnsLookupFailed, .notConnectedToInternet,
      ].contains(error.code),
      copy.isEpisode(of: row), copy.id == row.id, copy.season == row.season,
      copy.episode == row.episode, copy.revision == row.revision
    else { return nil }
    var target = copy
    target.playable = true
    return target
  }
}
