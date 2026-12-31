import Foundation
import MyMediaAPI

struct EpisodeIndex {
  enum Status: String, CaseIterable {
    case all = "全部"
    case unfinished = "未看完"
    case new = "未开始"
    case playing = "在看"
    case watched = "已看"

    func includes(_ row: Clip) -> Bool {
      switch self {
      case .all: true
      case .unfinished: !row.progress.watched
      case .new: row.itemViewingStatus == .unwatched
      case .playing: row.itemViewingStatus == .watching
      case .watched: row.itemViewingStatus == .finished
      }
    }
  }

  let seasons: [EpisodeSection]
  private let scope: String?

  init(_ rows: [Clip], current: Clip, season: String? = nil) {
    scope = season
    let matching = rows.filter {
      $0.isEpisode(of: current) && (season == nil || $0.season == season)
    }
    seasons = EpisodeSection.group(matching).map {
      EpisodeSection(id: $0.id, items: $0.representatives(currentID: current.id))
    }
  }

  private init(_ section: EpisodeSection) {
    scope = section.id
    seasons = [section]
  }

  func scoped(to season: String?) -> Self? {
    if scope == season { return self }
    guard scope == nil, let section = seasons.first(where: { $0.id == season }) else { return nil }
    return Self(section)
  }

  static func load(
    catalog: CatalogClient, current: Clip, episodes: [Clip], window: EpisodeWindow,
    season: String? = nil
  ) async throws -> Self {
    let totals = window.seasons.filter { season == nil || $0.season == season }
    let local = Self(episodes, current: current, season: season)
    // A strip can cover the selected season without containing the entire series.
    if !totals.isEmpty && (season != nil || (window.previous.isEmpty && window.following.isEmpty)) {
      let counts = Dictionary(uniqueKeysWithValues: local.seasons.map { ($0.id, $0.items.count) })
      if counts.count == totals.count,
        totals.allSatisfy({ counts[$0.season] == Int($0.count) })
      {
        return local
      }
    }
    let rows = try await EpisodeSection.index(for: current, season: season, fetch: catalog.fetch)
    let index = Self(rows, current: current, season: season)
    // Last-played order can change between cursor reads. Offer retry on incomplete results.
    let counts = Dictionary(uniqueKeysWithValues: index.seasons.map { ($0.id, $0.items.count) })
    guard !rows.isEmpty, totals.allSatisfy({ counts[$0.season, default: 0] >= Int($0.count) })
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
