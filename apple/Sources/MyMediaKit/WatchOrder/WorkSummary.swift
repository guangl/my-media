import Foundation
import SwiftUI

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
    VStack(alignment: .leading) {
      if let summary {
        if !summary.caption.isEmpty { Text(summary.caption) }
        if let date = summary.upcoming { Text("下一集播出 · " + date) }
      }
      NavigationLink("观看顺序与关联作品") { WatchOrder(client: client, clip: clip) }
    }.task(id: clip.id) {
      summary = try? await fetch(client, clip.libraryID, [clip.id])[
        clip.id]
    }
  }
}
