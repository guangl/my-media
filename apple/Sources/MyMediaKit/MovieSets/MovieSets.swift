import Foundation
import MyMediaTransport

struct MovieSet: Identifiable, Decodable {
  struct Version: Identifiable, Decodable {
    let id, path: String
    let playable: Bool
  }

  struct Film: Decodable {
    let key, title, date: String
    let future: Bool
    let versions: [Version]

    var status: String {
      if versions.isEmpty { return future ? "未上映" : date.isEmpty ? "日期待定" : "缺失" }
      return versions.contains(where: \.playable) ? "已收录" : "暂不可播放"
    }

    func selected(_ choices: [String: String]) -> Version? {
      versions.first { $0.playable && $0.id == choices[key] }
        ?? versions.first(where: \.playable)
    }
  }

  let id, title, poster, backdrop, summary: String
  let hidden, custom: Bool
  let owned, missing: Int
  let items: [Film]

  var coverIDs: [String] { items.compactMap { $0.selected([:])?.id } }

  var counts: String { "已收录 \(owned) 部 · 缺失 \(missing) 部" }

  static func artwork(_ path: String) -> URL? {
    guard path.hasPrefix("https://image.tmdb.org/"), let url = URL(string: path),
      url.host == "image.tmdb.org"
    else { return nil }
    return url
  }

  func queue(_ clips: [String: Clip], choices: [String: String]) -> [Clip] {
    items.compactMap { item in
      guard let version = item.selected(choices), let clip = clips[version.id], clip.playable
      else { return nil }
      return clip
    }
  }
}

struct MovieSets: Decodable {
  let collapsed: Bool
  let visible: [MovieSet]
  private var covered = Set<String>()
  private var anchors = [String: [MovieSet]]()

  private enum CodingKeys: CodingKey { case collapsed, groups }

  init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    collapsed = try container.decode(Bool.self, forKey: .collapsed)
    visible = try container.decode([MovieSet].self, forKey: .groups).filter { !$0.hidden }
    // One anchor per group, even when a series spans multiple catalog pages.
    for group in visible {
      let members = group.items.flatMap(\.versions).map(\.id)
      if let anchor = members.first { anchors[anchor, default: []].append(group) }
      covered.formUnion(members)
    }
  }

  struct Wall {
    var groups = [MovieSet]()
    var clips: [Clip]
    var count: Int { groups.count + clips.count }
  }

  func wall(_ clips: [Clip], merge: Bool) -> Wall {
    guard merge else { return Wall(clips: clips) }
    let matches = clips.flatMap { anchors[$0.id] ?? [] }
    return Wall(groups: matches, clips: clips.filter { !covered.contains($0.id) })
  }
}

extension PlaybackClient {
  func movieSets(_ library: String) async throws -> MovieSets {
    guard UUID(uuidString: library) != nil, let url = URL(string: address),
      ["http", "https"].contains(url.scheme), url.host != nil
    else { throw URLError(.badURL) }
    let endpoint = url.appending(path: "manage/collections").appending(component: library)
    let (data, response) = try await PendingReads.shared.data(
      for: URLRequest(url: endpoint, timeoutInterval: 10))
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode(MovieSets.self, from: data)
  }
}
