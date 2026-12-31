import Foundation
import MyMediaTransport

struct MovieSet: Identifiable, Decodable {
  struct Version: Identifiable, Decodable {
    let id, path: String
    let playable: Bool
  }

  struct Film: Decodable {
    let key, title, date: String
    var poster: String?
    let future: Bool
    let versions: [Version]

    var status: String {
      if versions.isEmpty { return future ? "未上映" : date.isEmpty ? "日期待定" : "缺失" }
      return versions.contains(where: \.playable) ? "已收录" : "暂不可播放"
    }

    var defaultVersion: Version? { versions.first(where: \.playable) }
  }

  let id, title, poster, backdrop, summary: String
  let hidden, custom: Bool
  let owned, missing: Int
  let items: [Film]
  var libraryId: String?

  var coverIDs: [String] { items.compactMap { $0.defaultVersion?.id } }

  var counts: String { "已收录 \(owned) 部 · 缺失 \(missing) 部" }

  static func artwork(_ path: String) -> URL? {
    guard path.hasPrefix("https://image.tmdb.org/"), let url = URL(string: path),
      url.host == "image.tmdb.org"
    else { return nil }
    return url
  }

  func releaseOrder(_ clips: [String: Clip], order: SortOrder = .reverse) -> [Film] {
    func released(_ film: Film) -> String {
      if !film.date.isEmpty { return film.date }
      return film.defaultVersion.flatMap { clips[$0.id]?.detail("date") } ?? ""
    }
    return items.sorted { lhs, rhs in
      let left = released(lhs)
      let right = released(rhs)
      if left.isEmpty != right.isEmpty { return !left.isEmpty }
      if left == right { return lhs.key < rhs.key }
      return order == .reverse ? left > right : left < right
    }
  }

  func queue(_ clips: [String: Clip], current: Clip? = nil) -> [Clip] {
    releaseOrder(clips, order: .forward).compactMap { item in
      if let current, item.versions.contains(where: { $0.id == current.id }) { return current }
      guard let version = item.defaultVersion, let clip = clips[version.id], clip.playable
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

  func containing(_ id: String) -> MovieSet? {
    let matches = visible.filter { group in
      group.coverIDs.count > 1
        && group.items.contains { film in
          film.versions.contains { $0.id == id && $0.playable }
        }
    }
    // Outside a collection there is no context to choose between overlapping sets.
    return matches.count == 1 ? matches.first : nil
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

struct MovieSetSubscriptions: Decodable, Sendable {
  let states: [String: String]
  let added: Int
  let failed: [String]
  let live, preview: Bool

  func remaining(in group: MovieSet) -> [String] {
    group.items.filter {
      $0.versions.isEmpty && !$0.future && !$0.date.isEmpty && states[$0.key] == "缺失"
    }.map(\.key)
  }

  func feedback(in group: MovieSet) -> String {
    let names = group.items.filter { failed.contains($0.key) }.map(\.title).joined(separator: "、")
    let result = "新增 \(added) 部订阅。"
    return names.isEmpty ? result : result + "未能订阅「\(names)」，请重试或检查已有订阅。"
  }
}

extension SubscriptionService {
  func collection(_ group: MovieSet, keys: [String] = []) async throws -> MovieSetSubscriptions {
    guard let library = group.libraryId else { throw URLError(.unsupportedURL) }
    let request = SubscriptionRequest(keys: keys, libraryId: library, groupId: group.id)
    let data = try await send("collection", request)
    return try JSONDecoder().decode(MovieSetSubscriptions.self, from: data)
  }
}

struct MovieSetCaption {
  let code, name, date, people, help: String
}

extension MovieSet.Film {
  func caption(_ clip: Clip?) -> MovieSetCaption {
    let numbered = clip?.provider == "av"
    let code = numbered ? clip?.externalID ?? "" : ""
    var name = title.isEmpty ? clip?.display ?? "" : title
    if !code.isEmpty, name.hasPrefix(code + " ") {
      name = String(name.dropFirst(code.count + 1))
    }
    let cast = clip?.detail(numbered ? "actresses" : "actors") ?? ""
    let directors = numbered ? "" : clip?.detail("directors") ?? ""
    let people = cast.isEmpty && !directors.isEmpty ? "导演 " + directors : cast
    let released = date.isEmpty ? clip?.detail("date") ?? "" : date
    let help = [title, people, directors, clip?.summary ?? ""]
      .filter { !$0.isEmpty }.joined(separator: "\n")
    return MovieSetCaption(code: code, name: name, date: released, people: people, help: help)
  }
}
