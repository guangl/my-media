import SwiftUI

struct EpisodeWatchStates {
  private(set) var season: Set<Bool> = []
  private(set) var series: Set<Bool> = []

  init(_ episodes: [Clip], current: Clip, watched: Bool, totals: [EpisodeWindow.Season] = []) {
    if !totals.isEmpty {
      for group in totals {
        var states = Set<Bool>()
        if group.watched > 0 { states.insert(true) }
        if group.watched < group.count { states.insert(false) }
        if group.season == current.season { season = states }
        if totals.count > 1 { series.formUnion(states) }
      }
      return
    }
    guard !current.series.isEmpty else { return }
    for episode in episodes {
      let state = episode.id == current.id ? watched : episode.progress.watched
      series.insert(state)
      if episode.season == current.season { season.insert(state) }
    }
    if !episodes.contains(where: { $0.season != current.season }) { series.removeAll() }
  }
}

struct DetailPlayback {
  var selected: Clip?
  var showing = false
  private(set) var launchID = UUID()
  private(set) var lastPlayed: Clip?
  private(set) var fromStart = false
  private var followingPlayback = false
  private var opened = false

  static func accepts(_ detail: Clip, replacing previous: Clip?) -> Bool {
    guard let previous else { return true }
    guard detail.id == previous.id else { return false }
    return (UInt64(detail.revision) ?? 0) >= (UInt64(previous.revision) ?? 0)
  }

  mutating func begin(restart: Bool) {
    launchID = UUID()
    fromStart = restart
    showing = true
  }

  mutating func didPlay(_ played: Clip) {
    selected = played
    lastPlayed = played
    followingPlayback = true
  }

  mutating func refresh(_ episodes: [Clip], recent: Clip?, preserveSelection: Bool) {
    guard !showing else { return }
    if followingPlayback, let played = lastPlayed {
      followingPlayback = false
      let updated = episodes.first { $0.id == played.id } ?? played
      lastPlayed = updated
      selected = EpisodeSection.destination(after: updated, in: episodes)
    } else if !opened {
      lastPlayed = recent
      if !preserveSelection, selected == nil {
        if let recent {
          selected = EpisodeSection.destination(after: recent, in: episodes)
        } else {
          // The catalog poster represents a work, not a specific episode.
          // EpisodeSection.load returns numeric season and episode order.
          selected =
            episodes.first {
              $0.playable && ($0.season.isEmpty || (Int($0.season) ?? 0) > 0)
                && (Int($0.episode) ?? 0) > 0
            } ?? episodes.first(where: \.playable)
        }
      }
    }
    opened = true
  }

  static func marking(_ rows: [Clip], target: Clip, scope: String, watched: Bool) -> [Clip] {
    rows.map { row in
      guard
        row.id == target.id || scope == "series"
          || (scope == "season" && row.season == target.season)
      else { return row }
      var changed = row
      changed.progress.watched = watched
      changed.progress.position = 0
      return changed
    }
  }

  @MainActor static func mark(
    _ item: Clip, scope: String, watched: Bool,
    send: (WatchRequest) async throws -> WatchReply
  ) async throws {
    var req = WatchRequest()
    req.action = "mark"
    req.itemID = item.id
    req.scope = scope
    req.watched = watched
    _ = try await send(req)
  }
}

// Keep dismissal out of the view that registers the player destination.
// On macOS a push can invalidate dismiss repeatedly while rebuilding that destination.
struct DetailDismissal: View {
  @Environment(\.dismiss) private var dismiss
  let sourceDeleted: Bool

  var body: some View {
    Color.clear
      .onChange(of: sourceDeleted) { _, deleted in
        if deleted { dismiss() }
      }
  }
}

struct DetailPlaybackDestination: ViewModifier {
  @Binding var state: DetailPlayback
  let client: PlaybackClient
  let item: Clip
  let episodes: [Clip]
  let exactVersion: Bool
  #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    @Environment(\.cinemaStyle) private var style
  #endif

  private var player: PlayerScreen {
    PlayerScreen(
      client: client, clip: item, episodes: episodes, mode: "auto", fromStart: state.fromStart,
      exactVersion: exactVersion, paged: item.supportsEpisodes, onPlaying: { state.didPlay($0) })
  }

  func body(content: Content) -> some View {
    #if os(macOS)
      content.onChange(of: state.launchID) { _, id in
        openWindow.play(player.environment(\.cinemaStyle, style)) {
          if state.launchID == id { state.showing = false }
        }
      }
    #else
      content.fullScreenCover(isPresented: $state.showing) { player }
    #endif
  }
}

/// Reuse full metadata without replaying stale progress, favorite or availability state.
@MainActor final class DetailFields {
  static let shared = DetailFields()
  private struct Key: Hashable {
    let server: String
    let id: String
  }
  private struct Entry {
    let revision: String
    let fields: [Mymedia_V1_FieldValue]
    let saved: ContinuousClock.Instant
  }
  private var entries: [Key: Entry] = [:]

  func selection(
    _ row: Clip, server: String, fetch: () async throws -> Clip?
  ) async throws -> Clip {
    if let cached = read(row, server: server) { return cached }
    guard let detail = try await fetch(), DetailPlayback.accepts(detail, replacing: row) else {
      throw URLError(.badServerResponse)
    }
    try Task.checkCancellation()
    save(detail, server: server)
    return detail
  }

  func save(_ item: Clip, server: String, now: ContinuousClock.Instant = .now) {
    guard !item.id.isEmpty, let revision = UInt64(item.revision) else { return }
    let key = Key(server: server, id: item.id)
    if let old = entries[key], let known = UInt64(old.revision), known > revision { return }
    if entries[key] == nil, entries.count >= 48,
      let oldest = entries.min(by: { $0.value.saved < $1.value.saved })
    {
      entries.removeValue(forKey: oldest.key)
    }
    entries[key] = Entry(revision: item.revision, fields: item.fields, saved: now)
  }

  func read(_ item: Clip, server: String, now: ContinuousClock.Instant = .now) -> Clip? {
    guard let hit = entries[Key(server: server, id: item.id)],
      hit.revision == item.revision, hit.saved.duration(to: now) < .seconds(45)
    else { return nil }
    var result = item
    result.fields = hit.fields
    return result
  }
}

extension ClipDetail {
  var watched: Bool {
    if resumeID == item.id { return resume.records.first?.watched ?? false }
    return episodes.first(where: { $0.id == item.id })?.progress.watched ?? item.progress.watched
  }

  @ViewBuilder var watchActions: some View {
    let states = EpisodeWatchStates(
      episodes, current: item, watched: watched, totals: window.seasons)
    if states.season.contains(false) {
      Button("将本季标记为已观看") { mark("season", true) }
    }
    if states.season.contains(true) {
      Button("将本季标记为未观看") { mark("season", false) }
    }
    if states.series.contains(false) {
      Button("将所有季标记为已观看") { mark("series", true) }
    }
    if states.series.contains(true) {
      Button("将所有季标记为未观看") { mark("series", false) }
    }
  }

  func refresh() async {
    do {
      let anchor = item.id
      await ProgressJournal.shared.flush(client)
      let result = try await client.records("resume", item: anchor)
      if !Task.isCancelled, !marking, item.id == anchor {
        resumeID = anchor
        resume = result
        if let index = episodes.firstIndex(where: { $0.id == anchor }) {
          episodes[index].progress = result.records.first ?? .init()
        }
      }
    } catch { if !Task.isCancelled { message = "未能读取续播进度" } }
  }
  func mark(_ scope: String, _ watched: Bool) {
    guard !marking else { return }
    let target = item
    let previous = episodes
    let previousResume = resume
    let previousID = resumeID
    marking = true
    episodes = DetailPlayback.marking(episodes, target: target, scope: scope, watched: watched)
    let change = ViewingChanges.shared.stage(
      client.address, target: target, rows: episodes, scope: scope, watched: watched)
    RecentEpisodes.shared.remember(episodes, client: client, library: library, clip: clip)
    resumeID = target.id
    resume.records = [.with { $0.watched = watched }]
    Task {
      defer { marking = false }
      do {
        try await DetailPlayback.mark(target, scope: scope, watched: watched) {
          try await client.watch($0)
        }
        message = ""
        RecentEpisodes.shared.remember(episodes, client: client, library: library, clip: clip)
        ViewingChanges.shared.finish(client.address, target: target, id: change, success: true)
        if !window.seasons.isEmpty { episodeRevision += 1 }
      } catch {
        ViewingChanges.shared.finish(client.address, target: target, id: change, success: false)
        RecentEpisodes.shared.remember(previous, client: client, library: library, clip: clip)
        episodes = previous
        if item.id == target.id {
          resume = previousResume
          resumeID = previousID
        }
        message = "未能更新观看状态"
      }
    }
  }
}
