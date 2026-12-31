import Foundation
import MyMediaTransport
import MyMediaUI
import SwiftUI

extension Clip {
  // A playlist or episode picker refers to one file's cut, even for a series.
  var itemViewingStatus: LibraryViewingStatus {
    if progress.watched { return .finished }
    return progress.position.isFinite && progress.position > 0 ? .watching : .unwatched
  }
}

enum LibraryViewingStatus: String {
  case unwatched = "未看"
  case watching = "观看中"
  case finished = "已看完"

  func badge(summary: WorkSummary?) -> String {
    guard self != .finished, let summary else { return rawValue }
    let remaining = summary.episodes + summary.specials - summary.watched
    return remaining > 0 ? "\(remaining) 集未看" : rawValue
  }

  static func status(for clip: Clip, summary: WorkSummary?) -> Self? {
    if !clip.series.isEmpty && !clip.episode.isEmpty {
      guard let status = summary?.viewingStatus else { return nil }
      if status == .unwatched && clip.progress.position > 0 && !clip.progress.watched {
        return .watching
      }
      return status
    }
    return clip.itemViewingStatus
  }
}

struct WorkSummary: Decodable {
  let seasons: Int
  let episodes: Int
  let specials: Int
  var watched: Int
  let missing: Int
  let upcoming: String?
  let fresh: Bool
  let versions: Int
  var films: Int?
  var inProgress: Bool?

  var viewingStatus: LibraryViewingStatus? {
    let total = episodes + specials
    guard total > 0 else { return nil }
    if watched >= total { return .finished }
    return watched > 0 || inProgress == true ? .watching : .unwatched
  }

  var posterCaption: String {
    var parts = [String]()
    if seasons > 0 { parts.append("\(seasons) 季") }
    if episodes > 0 { parts.append("\(episodes) 集") }
    if specials > 0 { parts.append("\(specials) 特别篇") }
    if versions > 1 { parts.append("\(versions) 版本") }
    if missing > 0 { parts.append("缺 \(missing) 集") }
    return parts.joined(separator: " · ")
  }

  var caption: String {
    var parts = [String]()
    if seasons > 0 { parts.append("\(seasons) 季") }
    if episodes > 0 { parts.append("\(episodes) 集") }
    if let films, films > 0 { parts.append("\(films) 部剧场版") }
    if specials > 0 { parts.append("\(specials) 特别篇") }
    if episodes + specials > 0 {
      parts.append("\(watched) 已看 · \(max(0, episodes + specials - watched)) 未看")
    }
    if versions > 1 { parts.append("\(versions) 版本") }
    if missing > 0 { parts.append("缺 \(missing) 集") }
    if fresh { parts.append("新集") }
    return parts.joined(separator: " · ")
  }

  static func read(_ client: PlaybackClient, library: String, ids: [String]) async throws
    -> [String: Self]
  {
    guard !ids.isEmpty, ids.count <= 50, UUID(uuidString: library) != nil,
      let url = URL(string: client.address)?.appending(path: "api/work-summary/" + library)
    else { throw URLError(.badURL) }
    var request = URLRequest(url: url)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.httpBody = try JSONEncoder().encode(ids)
    let (data, response) = try await PendingReads.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode([String: Self].self, from: data)
  }
}

struct EpisodeSummary: View {
  let client: PlaybackClient
  let clip: Clip
  var fetch: @MainActor (PlaybackClient, String, [String]) async throws -> [String: WorkSummary] = {
    try await WorkSummary.read($0, library: $1, ids: $2)
  }
  @State private var summary: WorkSummary?
  var body: some View {
    HStack(spacing: 14) {
      if let summary, summary.missing > 0 {
        MediaInlineState("全剧缺 \(summary.missing) 集", icon: "exclamationmark.circle", warning: true)
      }
      if let date = summary?.upcoming, !date.isEmpty {
        MediaInlineState("下一集播出 · " + date, icon: "calendar")
      }
    }.font(.subheadline).foregroundStyle(.secondary)
      .task(id: [clip.libraryID, clip.workKey, clip.series]) {
        summary = nil
        guard !clip.series.isEmpty else { return }
        let value = try? await fetch(client, clip.libraryID, [clip.id])[clip.id]
        if !Task.isCancelled { summary = value }
      }
  }
}

// Keep pending marks visible across navigation until a fresh server summary arrives.
@MainActor @Observable final class ViewingChanges {
  static let shared = ViewingChanges()
  private struct Key: Hashable {
    let server: String
    let work: String
    init(_ server: String, _ clip: Clip) {
      self.server = server
      work = clip.workKey.isEmpty ? clip.id : clip.workKey
    }
  }
  private struct Change {
    let id: UUID
    let count: Int
    let all: Bool?
    let progress: Bool
    var saving = true
  }
  private var changes: [Key: Change] = [:]
  private var revisions: [String: Int] = [:]

  func revision(_ server: String) -> Int { revisions[server, default: 0] }

  func stage(_ server: String, target: Clip, rows: [Clip], scope: String, watched: Bool) -> UUID {
    let id = UUID()
    let episodes = EpisodeSection.group(rows).flatMap { $0.representatives(currentID: target.id) }
    changes[Key(server, target)] = Change(
      id: id, count: episodes.count(where: { $0.progress.watched }),
      all: scope == "series" || target.series.isEmpty ? watched : nil,
      progress: episodes.contains { !$0.progress.watched && $0.progress.position > 0 })
    return id
  }

  func finish(_ server: String, target: Clip, id: UUID, success: Bool) {
    let key = Key(server, target)
    guard changes[key]?.id == id else { return }
    if success { changes[key]?.saving = false } else { changes[key] = nil }
    CatalogPreviewStore.shared.invalidate(server)
    revisions[server, default: 0] += 1
  }

  func playbackSaved(_ server: String, library: String? = nil) {
    ShelfStore.shared(PlaybackClient(address: server)).preview = nil
    RecentEpisodes.shared.invalidate(server, library: library)
    CatalogPreviewStore.shared.invalidate(server)
    revisions[server, default: 0] += 1
  }

  func sourcesDeleted(_ server: String) {
    ShelfStore.shared(PlaybackClient(address: server)).clearHomeCards()
    CatalogPreviewStore.shared.invalidate(server)
    revisions[server, default: 0] += 1
  }

  func summary(_ server: String, _ clip: Clip, _ original: WorkSummary?) -> WorkSummary? {
    guard var value = original, let change = changes[Key(server, clip)] else { return original }
    let total = value.episodes + value.specials
    value.watched = change.all.map { $0 ? total : 0 } ?? min(change.count, total)
    value.inProgress = change.progress
    return value
  }

  func status(_ server: String, _ clip: Clip, _ summary: WorkSummary?) -> LibraryViewingStatus? {
    if let change = changes[Key(server, clip)] {
      if let watched = change.all { return watched ? .finished : .unwatched }
      return summary?.viewingStatus
    }
    return LibraryViewingStatus.status(for: clip, summary: summary)
  }

  func confirm(_ server: String, items: [Clip], summaries: [String: WorkSummary]) {
    for clip in items where summaries[clip.id] != nil {
      let key = Key(server, clip)
      if changes[key]?.saving == false { changes[key] = nil }
    }
  }
}
