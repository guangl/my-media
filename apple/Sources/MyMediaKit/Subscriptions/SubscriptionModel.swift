import Foundation

struct SubscriptionShow: Codable, Sendable {
  var kind: String?
  var title: String
  var originalTitle: String?
  var image: String?
  var poster: String?
  var bgm: Int
  var airTime: String?
  var episode: Int?
  var day: Int
  var total: Int
  var enabled: Bool?
  var ref: String?
  var season: Int?
  var year: Int?
  var source: String?
  var releaseDate: String?
  var upcoming: Bool?

  var displayTitle: String {
    title.replacingOccurrences(
      of: #"(?<=\S)(?:\s*[（(]\d{4}[）)]|\s*\[tmdbid=\d+\])+$"#, with: "", options: .regularExpression
    )
  }
}

struct SubscriptionJob: Decodable, Sendable {
  let title: String
  let state: String
  let progress: Double
  let tag: String
  let error: String?
  let timestamp: Double

  enum CodingKeys: String, CodingKey {
    case title, state, progress, tag, error
    case timestamp = "at"
  }
}

struct SubscriptionSnapshot: Decodable, Sendable {
  struct Item: Decodable, Identifiable {
    let id: String
    let title: String
    let image: String?
    let kind: String?
    let typeName: String
    let status: String
    let progress: String
    let hint: String?
    let updated: Double
    struct Preparation: Decodable, Sendable {
      let episode: Int?
      let subtitles: String?
      let details: SubscriptionDetails?
    }
    let preparation: Preparation?
  }
  let kinds: [String]
  let canPrepare: Bool?
  let people: [PersonRule]?
  let sources: [String: String]?

  var choices: [SubscriptionKind] {
    SubscriptionKind.allCases.filter { $0 != .avCode || kinds.contains($0.rawValue) }
  }
  let items: [Item]
  let shows: [String: SubscriptionShow]
  let jobs: [String: SubscriptionJob]
  struct Downloader: Decodable {
    let connected: Bool
    let version: String?
    let total: Int?
    let downloading: Int?
  }
  let downloader: Downloader?
  let preview: Bool
  let live: Bool
  let interval: Int?
  struct PersonalFeed: Decodable {
    let connected: Bool
    let matched: Int?
    let added: Int?
    let error: String?
  }
  let anibt: PersonalFeed?
}

enum SubscriptionKind: String, CaseIterable, Sendable {
  case anime, movie, series
  case avCode = "av"
  case novel, comic, music

  var usesMediaSearch: Bool { self == .avCode || self == .movie || self == .series }

  var label: String {
    switch self {
    case .anime: "番剧"
    case .movie: "电影"
    case .series: "电视剧"
    case .avCode: "AV 番号"
    case .novel: "小说"
    case .comic: "漫画"
    case .music: "音乐"
    }
  }
}

extension SubscriptionKind {
  var symbol: String {
    switch self {
    case .anime: "film.stack"
    case .movie: "film"
    case .series: "tv"
    case .avCode: "lock.fill"
    case .novel: "book"
    case .comic: "books.vertical"
    case .music: "music.note"
    }
  }
}

/// Build filter choices and lookup keys once per state response. Duplicate
/// identifiers keep the first key the original dictionary traversal would use.
struct SubscriptionLibrary: Sendable {
  let data: SubscriptionSnapshot
  let types: [String]
  let statuses: [String]
  private let keys: [SubscriptionID: String]
  private let hints: [String: String]

  init(_ data: SubscriptionSnapshot) {
    self.data = data
    types = Set(data.items.map(\.typeName)).sorted()
    statuses = Set(data.items.map(\.status)).sorted()
    var details = [String: String]()
    for item in data.items {
      if let hint = item.hint, !hint.isEmpty { details[item.id] = hint }
    }
    hints = details
    var index = [SubscriptionID: String]()
    for (key, show) in data.shows {
      guard let kind = show.kind.flatMap(SubscriptionKind.init),
        let id = show.identifier(for: kind), index[id] == nil
      else { continue }
      index[id] = key
    }
    keys = index
  }

  func key(for show: SubscriptionShow, kind: SubscriptionKind) -> String? {
    show.identifier(for: kind).flatMap { keys[$0] }
  }

  func hint(for key: String) -> String? { hints[key] }

  func matching(type: String, status: String, text: String) -> [SubscriptionSnapshot.Item] {
    if type.isEmpty && status.isEmpty && text.isEmpty { return data.items }
    return data.items.filter {
      (type.isEmpty || $0.typeName == type) && (status.isEmpty || $0.status == status)
        && (text.isEmpty || $0.title.localizedCaseInsensitiveContains(text))
    }
  }
}

func subscriptionFraction(_ progress: String) -> Double? {
  let parts = progress.split(separator: "/", omittingEmptySubsequences: false)
    .map { $0.trimmingCharacters(in: .whitespaces) }
  guard parts.count == 2, parts.allSatisfy({ $0.allSatisfy { $0.isASCII && $0.isNumber } }),
    let current = Int(parts[0]), let total = Int(parts[1]), total > 0, current <= total
  else { return nil }
  return Double(current) / Double(total)
}
