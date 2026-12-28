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
  let key: String?
  let speed: Double?

  var progressText: String {
    if progress >= 1 { return "100.0%" }
    let percent = min(99.9, max(0, progress) * 100)
    let rate = (speed ?? 0) / 1_048_576
    return String(format: "%.1f%%", percent)
      + (rate > 0 ? String(format: " · %.2f MiB/s", rate) : "")
  }

  func displayStatus(_ status: String) -> String {
    guard status == "下载中", progress >= 1 else { return status }
    switch state {
    case "checkingUP", "checkingDL", "checkingResumeData": return "校验中"
    case "uploading", "stalledUP", "pausedUP", "stoppedUP", "forcedUP", "queuedUP", "等待入库":
      return "等待入库"
    default: return "确认中"
    }
  }

  enum CodingKeys: String, CodingKey {
    case title, state, progress, tag, error, key, speed
    case timestamp = "at"
  }
}

struct SubscriptionSnapshot: Decodable, Sendable {
  struct Preparation: Decodable, Sendable {
    let episode: Int?
    let subtitles: String?
    let details: SubscriptionDetails?
  }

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
    let preparation: Preparation?

    var progressLabel: String {
      guard kind == "anime" || kind == "series" else { return progress }
      var label = progress
      if subscriptionFraction(progress) != nil {
        label = "已入库 " + progress + (progress.hasSuffix("集") ? "" : " 集")
      }
      if ["待补齐", "补齐排队中"].contains(status), let hint, hint.hasPrefix("缺少第") {
        label += " · 缺" + hint.dropFirst(2)
      }
      return label
    }

    var subtitleLabel: String? {
      guard let text = preparation?.subtitles, !text.isEmpty else { return nil }
      if kind == "anime" || kind == "series", let episode = preparation?.episode, episode > 0 {
        return "字幕 · 第 \(episode) 集 · " + text
      }
      return "字幕 · " + text
    }
  }
  let kinds: [String]
  let pendingMigration: Int?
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
    case .avCode: "film"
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
  let transfers: [String: SubscriptionJob]
  private let keys: [SubscriptionID: String]
  private let hints: [String: String]

  init(_ data: SubscriptionSnapshot) {
    self.data = data
    var active: [String: SubscriptionJob] = [:]
    for job in data.jobs.values where !["完成", "取消"].contains(job.state) {
      if let key = job.key, job.timestamp >= (active[key]?.timestamp ?? 0) { active[key] = job }
    }
    transfers = active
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
  let value = progress.trimmingCharacters(in: .whitespaces)
  let numeric = value.hasSuffix("集") ? value.dropLast() : value[...]
  let parts = numeric.split(separator: "/", omittingEmptySubsequences: false)
    .map { $0.trimmingCharacters(in: .whitespaces) }
  guard parts.count == 2, parts.allSatisfy({ $0.allSatisfy { $0.isASCII && $0.isNumber } }),
    let current = Int(parts[0]), let total = Int(parts[1]), total > 0, current <= total
  else { return nil }
  return Double(current) / Double(total)
}
