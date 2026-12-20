import Foundation
import SwiftUI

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
    if clip.progress.watched { return .finished }
    return clip.progress.position > 0 ? .watching : .unwatched
  }
}

struct WorkSummary: Decodable {
  let seasons: Int
  let episodes: Int
  let specials: Int
  let watched: Int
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
    let (data, response) = try await URLSession.shared.data(for: request)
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
        Label("全剧缺 \(summary.missing) 集", systemImage: "exclamationmark.circle")
          .foregroundStyle(.orange)
      }
      if let date = summary?.upcoming, !date.isEmpty {
        Label("下一集播出 · " + date, systemImage: "calendar")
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
