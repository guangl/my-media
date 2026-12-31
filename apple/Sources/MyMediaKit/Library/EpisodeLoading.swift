import MyMediaAPI
import MyMediaUI
import SwiftUI

extension Clip {
  @MainActor func downloaded(on client: PlaybackClient) -> Bool {
    guard let store = DownloadStore.shared else { return false }
    _ = store.revision
    guard let copy = try? store.lookup(client.address, item: id) else { return false }
    return store.localFile(copy) != nil
  }

  private var episodicLibrary: Bool {
    ["", "anime", "series", "documentary"].contains(libraryKind)
  }

  func isEpisode(of work: Clip) -> Bool {
    !id.isEmpty && libraryID == work.libraryID && series == work.series && workKey == work.workKey
  }

  var supportsEpisodes: Bool {
    episodicLibrary && !series.isEmpty
  }

  var supportsEpisodeSkips: Bool {
    episodicLibrary && (!series.isEmpty || !episode.isEmpty)
  }

  var episodeBlock: String? {
    playable ? nil : (reason.isEmpty ? "暂不可播" : reason)
  }
}

extension EpisodeSection {
  /// For a full batch or the finder, fetch a compact index without changing the detail rail.
  static func index(
    for work: Clip, season: String?,
    fetch: (CatalogClient.Request) async throws -> CatalogClient.Page
  ) async throws -> [Clip] {
    let result = try await load(library: work.libraryID, clip: work) { original in
      var request = original
      request.episodeIndex = true
      request.displayOnly = true
      if let season, UInt16(season) != nil {
        request.criteria = [
          .with {
            $0.key = "season"
            $0.value = season
          }
        ]
      }
      var page = try await fetch(request)
      // Catalog workKey criteria refer to collection identities, not episode work keys.
      page.items.removeAll { !$0.isEpisode(of: work) || (season != nil && $0.season != season) }
      return page
    }
    return result.rows
  }

  static func load(
    client: PlaybackClient, library: String, clip: Clip,
    compact: Bool = false
  )
    async throws
    -> (rows: [Clip], last: Clip?)
  {
    try await load(library: library, clip: clip) { original in
      var request = original
      request.episodeIndex = compact
      request.displayOnly = request.episodeIndex
      return try await CatalogClient(client.address).fetch(request)
    }
  }

  static func load(
    library: String, clip: Clip,
    fetch: (Mymedia_V1_CatalogRequest) async throws -> Mymedia_V1_CatalogResponse
  ) async throws -> (rows: [Clip], last: Clip?) {
    guard clip.supportsEpisodes else { return ([], nil) }
    var req = Mymedia_V1_CatalogRequest()
    req.libraryID = library
    req.skipStats = true
    req.includeProgress = true
    req.exactSeries = clip.series
    req.query = clip.series
    req.sort = "last_watch_desc"
    var items: [Clip] = []
    var seen = Set<String>()
    var cursors = Set<String>()
    repeat {
      try Task.checkCancellation()
      let page = try await fetch(req)
      for row in page.items where row.series == clip.series {
        guard clip.workKey.isEmpty || row.workKey.isEmpty || row.workKey == clip.workKey,
          seen.insert(row.id).inserted
        else { continue }
        items.append(row)
      }
      guard page.next.isEmpty || cursors.insert(page.next).inserted else {
        throw URLError(.badServerResponse)
      }
      req.after = page.next
    } while !req.after.isEmpty
    try Task.checkCancellation()
    let recent = items.first { $0.progress.position > 0 || $0.progress.watched }
    let last = recent.flatMap { anchor in
      items.first { $0.id == anchor.progress.itemID } ?? anchor
    }
    let keys = items.map { (Int($0.season) ?? 0, Int($0.episode) ?? 0, $0.path) }
    let rows = items.indices.sorted { keys[$0] < keys[$1] }.map { items[$0] }
    return (rows, last)
  }

  static func nearbyStills(_ rows: [Clip], current: Clip, client: PlaybackClient) -> [URL] {
    guard let index = rows.firstIndex(where: { $0.id == current.id }) else { return [] }
    return [0, -1, 1, -2, 2].compactMap { offset in
      let position = index + offset
      guard rows.indices.contains(position), rows[position].season == current.season else {
        return nil
      }
      let row = rows[position]
      return row.detailImage(row.detail("still"), client: client)
    }
  }

  static func destination(after last: Clip, in rows: [Clip]) -> Clip {
    guard last.progress.watched, let numberInSeason = Int(last.episode), numberInSeason < Int.max,
      let index = rows.firstIndex(where: { $0.id == last.id })
    else { return last }
    let remainder = rows.dropFirst(index + 1).drop {
      $0.season == last.season && $0.episode == last.episode
    }
    guard let next = remainder.first, let number = Int(next.episode) else { return last }
    if next.season == last.season {
      guard number == numberInSeason + 1 else { return last }
    } else {
      guard number == 1, let previous = Int(last.season), previous < Int.max,
        Int(next.season) == previous + 1
      else { return last }
    }
    return remainder.first { $0.season == next.season && $0.episode == next.episode && $0.playable }
      ?? last
  }
}

@MainActor final class RecentEpisodes {
  static let shared = RecentEpisodes()
  private struct Key: Hashable {
    let server: String
    let library: String
    let work: String
  }
  private struct Preview {
    let rows: [Clip]
    let saved: ContinuousClock.Instant
  }
  private var pages: [Key: Preview] = [:]
  func invalidate(_ server: String, library: String? = nil) {
    pages = pages.filter {
      $0.key.server != server || (library != nil && $0.key.library != library)
    }
  }

  func prepareFeatured(_ clip: Clip, client: PlaybackClient) async {
    guard !clip.series.isEmpty, !clip.workKey.isEmpty, !clip.libraryID.isEmpty else { return }
    do {
      try await Task.sleep(for: .milliseconds(300))
      var rows = read(client, library: clip.libraryID, clip: clip)
      if rows.isEmpty {
        // A banner should never page through an entire long-running series.
        let result = try await EpisodeWindow.fetch(
          client, library: clip.libraryID, clip: clip, anchor: "recent", fillSeason: true)
        try Task.checkCancellation()
        rows = result.items
        if read(client, library: clip.libraryID, clip: clip).isEmpty {
          remember(rows, client: client, library: clip.libraryID, clip: clip)
        }
      }
      let urls = EpisodeSection.nearbyStills(rows, current: clip, client: client)
      await prefetchArtwork(Array(urls.prefix(3)), pixels: 640)
    } catch { return }
  }

  func remember(_ rows: [Clip], client: PlaybackClient, library: String, clip: Clip) {
    // Keep a whole navigation page without raising the previous 8 × 250 row budget.
    guard !clip.workKey.isEmpty, !rows.isEmpty, rows.count <= 500 else { return }
    let key = Key(server: client.address, library: library, work: clip.workKey)
    pages.removeValue(forKey: key)
    var count = pages.values.reduce(rows.count) { $0 + $1.rows.count }
    while pages.count >= 8 || count > 2_000 {
      guard let oldest = pages.min(by: { $0.value.saved < $1.value.saved }) else { break }
      count -= oldest.value.rows.count
      pages.removeValue(forKey: oldest.key)
    }
    pages[key] = Preview(rows: rows, saved: .now)
  }
  func read(_ client: PlaybackClient, library: String, clip: Clip) -> [Clip] {
    guard let hit = pages[Key(server: client.address, library: library, work: clip.workKey)],
      hit.saved.duration(to: .now) < .seconds(45)
    else { return [] }
    return hit.rows
  }
}

enum EpisodeEntry {
  case work, arrival, exact

  typealias Page = EpisodeWindow.Page

  @MainActor func load(clipID: String, fetch: (String) async throws -> Page) async throws
    -> (page: Page, preserveSelection: Bool)
  {
    let page = try await fetch(self == .work ? "recent" : clipID)
    guard self != .exact else { return (page, true) }
    let unfinished = (page, self == .arrival)
    let seasons = page.episodeSeasons
    var opening = page
    if seasons.isEmpty {
      // Legacy servers return the complete episode list.
      guard page.items.allSatisfy({ $0.progress.watched }) else { return unfinished }
    } else {
      guard seasons.allSatisfy({ $0.count > 0 && $0.watched == $0.count }) else {
        return unfinished
      }
      let first =
        seasons.first { $0.season.isEmpty || (Int($0.season) ?? 0) > 0 }
        ?? seasons[0]
      if !first.firstID.isEmpty && !page.items.contains(where: { $0.id == first.firstID }) {
        opening = try await fetch("start:" + first.firstID)
      }
    }
    // Reuse the first-playable selection without offering a completed episode as a resume point.
    opening.episodeRecent = ""
    return (opening, false)
  }
}

struct EpisodeWindow {
  typealias Page = Mymedia_V1_CatalogResponse
  typealias Season = Mymedia_V1_EpisodeSeason
  var seasons: [Season] = []
  var previous = ""
  var following = ""

  static func selectsEpisode(_ anchor: String) -> Bool {
    !anchor.isEmpty && !anchor.hasPrefix("start:")
  }

  static func request(library: String, clip: Clip, anchor: String) -> Mymedia_V1_CatalogRequest {
    .with {
      $0.libraryID = library
      $0.exactSeries = clip.series
      $0.skipStats = true
      $0.includeProgress = true
      $0.sort = "last_watch_desc"
      $0.episodeIndex = true
      $0.displayOnly = true
      $0.episodeWork = clip.workKey
      $0.episodeAnchor = anchor
    }
  }

  static func seasonStart(_ page: Page, anchor: String) -> String? {
    let id = anchor == "recent" ? page.episodeRecent : anchor
    guard !anchor.hasPrefix("start:"), let item = page.items.first(where: { $0.id == id }),
      let season = page.episodeSeasons.first(where: { $0.season == item.season }),
      season.count <= 24, !season.firstID.isEmpty
    else { return nil }
    let section = EpisodeSection(
      id: item.season, items: page.items.filter { $0.season == item.season })
    guard section.representatives(currentID: id).count < Int(season.count) else { return nil }
    return "start:" + season.firstID
  }

  // Build at most two 12-episode pages before the strip gets its initial scroll position.
  static func filledSeason(
    _ page: Page, anchor: String, load: (String) async throws -> Page
  ) async throws -> Page {
    guard let start = seasonStart(page, anchor: anchor) else { return page }
    let id = anchor == "recent" ? page.episodeRecent : anchor
    guard let item = page.items.first(where: { $0.id == id }),
      let season = page.episodeSeasons.first(where: { $0.season == item.season })
    else { return page }
    var full = page.items.first?.id == season.firstID ? page : try await load(start)
    if season.count > 12, !full.episodeFollowing.isEmpty {
      let next = full.episodeFollowing
      try Task.checkCancellation()
      let second = try await load(next)
      var window = EpisodeWindow()
      window.replace(full)
      window.extend(second, at: next, rows: &full.items)
      full.episodeFollowing = window.following
    }
    let section = EpisodeSection(
      id: item.season, items: full.items.filter { $0.season == item.season })
    guard section.items.contains(where: { $0.id == id }),
      section.representatives(currentID: id).count == Int(season.count)
    else { return page }
    full.episodeRecent = page.episodeRecent
    return full
  }

  static func fetch(
    _ client: PlaybackClient, library: String, clip: Clip, anchor: String, fillSeason: Bool = false
  )
    async throws -> Page
  {
    guard clip.supportsEpisodes else { return Page() }
    var page = try await CatalogClient(client.address).fetch(
      request(library: library, clip: clip, anchor: anchor))
    try Task.checkCancellation()
    if fillSeason {
      let filled = try? await filledSeason(page, anchor: anchor) { start in
        try await CatalogClient(client.address).fetch(
          request(library: library, clip: clip, anchor: start))
      }
      if let filled { page = filled }
    }
    try Task.checkCancellation()
    if page.episodeSeasons.isEmpty && !page.items.isEmpty {
      // Older servers ignore the window fields. Preserve their ordering and work filtering.
      let legacy = try await EpisodeSection.load(
        client: client, library: library, clip: clip, compact: true)
      page.items = legacy.rows
      page.episodeRecent = legacy.last?.id ?? ""
    }
    return page
  }

  mutating func replace(_ page: Page) {
    seasons = page.episodeSeasons
    previous = page.episodePrevious
    following = page.episodeFollowing
  }

  func prefetch(_ id: String, in rows: [Clip]) -> String {
    guard !previous.isEmpty || !following.isEmpty,
      let index = rows.firstIndex(where: { $0.id == id })
    else { return "" }
    // A multi-version episode occupies just one cell.
    func nearEdge(_ slice: ArraySlice<Clip>) -> Bool {
      var seen = Set<String>()
      for row in slice {
        let key = row.episode.isEmpty ? row.id : row.season + "/" + row.episode
        seen.insert(key)
        if seen.count > 4 { return false }
      }
      return true
    }
    if !previous.isEmpty && nearEdge(rows[...index]) { return previous }
    if !following.isEmpty && nearEdge(rows[index...]) { return following }
    return ""
  }

  mutating func extend(_ page: Page, at anchor: String, rows: inout [Clip]) {
    guard !anchor.isEmpty, anchor == previous || anchor == following else { return }
    let known = Set(rows.map(\.id))
    let added = page.items.filter { !known.contains($0.id) }
    if anchor == previous {
      previous = page.episodePrevious
      rows.insert(contentsOf: added, at: 0)
    } else {
      following = page.episodeFollowing
      rows.append(contentsOf: added)
    }
    if !page.episodeSeasons.isEmpty { seasons = page.episodeSeasons }
  }
}
