import Foundation

struct WorkGroup: Identifiable, Decodable {
  struct Member: Identifiable, Decodable {
    let id, title, year, kind: String
    let files: Int
    let edited, saved: Bool
    var basis: String?
  }

  let id, title: String
  let items: [Member]
  var saved: Bool?

  static let kinds = ["movie", "series", "anime", "documentary"]
  static let labels = ["movie": "电影", "series": "剧集", "anime": "番剧", "documentary": "纪录片"]

  var kinds: [String] { Self.kinds.filter { kind in items.contains { $0.kind == kind } } }
  var display: String { title }
  var subtitle: String {
    if items.isEmpty { return "暂无可用片源" }
    return kinds.compactMap { Self.labels[$0] }.joined(separator: " · ")
      + (items.count > 1 ? " · \(items.count) 部" : "")
  }

  func cover(kind: String, favorites: Bool) -> Member? {
    items.first { (kind.isEmpty || $0.kind == kind) && (!favorites || $0.saved) } ?? items.first
  }
}

struct WorkPage: Decodable {
  let groups: [WorkGroup]
  let more: Bool
  var suggestions: [Suggestion] = []
  struct Suggestion: Decodable, Identifiable {
    let id, title, kind, year: String
  }
}

struct WorkQuery: Encodable, Equatable {
  var search = ""
  var kind = ""
  var favorites = false
  var item = ""
  var work = ""
  var offset = 0
}

extension PlaybackClient {
  private func workRequest(_ path: String, _ body: some Encodable, status: Int) async throws -> Data
  {
    guard let url = URL(string: address), ["http", "https"].contains(url.scheme), url.host != nil
    else { throw URLError(.badURL) }
    var request = URLRequest(url: url.appending(path: path), timeoutInterval: 15)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.httpBody = try JSONEncoder().encode(body)
    let (data, response) = try await URLSession.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == status else {
      throw URLError(.badServerResponse)
    }
    return data
  }

  func works(_ query: WorkQuery) async throws -> WorkPage {
    let data = try await workRequest("api/works", query, status: 200)
    return try JSONDecoder().decode(WorkPage.self, from: data)
  }

  func editWork(_ id: String, action: String, name: String = "", work: String = "") async throws {
    guard UUID(uuidString: id) != nil else { throw URLError(.badURL) }
    _ = try await workRequest(
      "api/works/" + id, ["action": action, "name": name, "work": work], status: 204)
  }
}
