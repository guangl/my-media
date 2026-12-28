import MyMediaAPI
import MyMediaUI
import SwiftUI

extension Mymedia_V1_CatalogItem {
  var privateWorkTitle: String? {
    let name = detail("title").isEmpty ? title : detail("title")
    guard provider == "av", !name.isEmpty, name != (series.isEmpty ? title : series) else {
      return nil
    }
    return name
  }

  var workLabel: String { title.isEmpty ? series : title }

  var display: String {
    let name = workLabel
    guard !episode.isEmpty else { return name }
    let number = season.isEmpty ? "第 " + episode + " 集" : "S" + season + " E" + episode
    return name.isEmpty ? number : name + " · " + number
  }
  var hasPoster: Bool { thumbnail.hasPrefix("/images/posters/") }

  func artwork(width: Int) -> String {
    guard hasPoster else { return thumbnail }
    guard [240, 480, 960].contains(width) else { return thumbnail }
    for suffix in ["-480-q82-v1.webp", "-960-q82-v1.webp", "-1440-q90-v1.webp"]
    where thumbnail.hasSuffix(suffix) {
      return String(thumbnail.dropLast(suffix.count)) + "-\(width)-q82-v1.webp"
    }
    return thumbnail
  }

  var summary: String {
    for key in ["episodeSummary", "summary"] {
      if let field = fields.first(where: { $0.key == key }), !field.value.isEmpty {
        return field.value
      }
    }
    return ""
  }

  func detail(_ key: String) -> String {
    fields.first(where: { $0.key == key })?.value.trimmingCharacters(in: .whitespacesAndNewlines)
      ?? ""
  }

  var episodeCaption: String {
    let name = detail("episodeTitle")
    if name.isEmpty { return episode.isEmpty ? title : "第 " + episode + " 集" }
    return episode.isEmpty ? name : episode + ". " + name
  }

  var detailScores: [(source: String, value: String)] {
    let primary = provider.lowercased()
    var result: [(String, String)] = []
    for key in [primary] + ["tmdb", "imdb", "bangumi"].filter({ $0 != primary }) {
      let score =
        key == primary && !detail("rating").isEmpty ? detail("rating") : detail(key + "Score")
      guard !score.isEmpty else { continue }
      let name =
        ["tmdb": "TMDB", "imdb": "IMDb", "bangumi": "Bangumi", "": "评分"][key] ?? key.uppercased()
      result.append((name, score))
    }
    return result
  }

  var productionNotes: [String] {
    let original = detail("original")
    let origin = ["country", "language", "status"].map { detail($0) }
      .filter { !$0.isEmpty }.joined(separator: "  ·  ")
    let studios = detail("companies")
    return [
      original == title || original == series ? "" : original,
      origin,
      studios.isEmpty ? "" : "制作  " + studios,
    ].filter { !$0.isEmpty }
  }

  var episodeLabel: String {
    let number = episode.isEmpty ? "" : "第 " + episode + " 集"
    return [number, detail("episodeTitle")].filter { !$0.isEmpty }.joined(separator: " · ")
  }
}

struct ClipInfo: View {
  let item: Clip
  private static let labels = [
    ("original", "原名"), ("aliases", "别名"), ("date", "上映日期"), ("status", "播出状态"),
    ("country", "国家或地区"), ("language", "原始语言"), ("votes", "评分人数"),
    ("distributors", "发行公司"),
    ("genres", "类型"), ("tags", "标签"), ("companies", "制作公司"),
    ("directors", "导演"), ("actors", "演员"), ("voices", "声优"), ("characters", "角色"),
  ]

  var body: some View {
    let rows = Self.labels.filter { !item.detail($0.0).isEmpty }
    let rating = item.detail("rating")
    if !rows.isEmpty || !rating.isEmpty {
      Section("作品资料") {
        if !rating.isEmpty {
          LabeledContent(
            item.provider.isEmpty ? "评分" : item.provider.uppercased() + " 评分", value: rating)
        }
        ForEach(["tmdb", "imdb", "bangumi"], id: \.self) { source in
          let score = item.detail(source + "Score")
          let votes = item.detail(source + "Votes")
          if !score.isEmpty && (source != item.provider || rating.isEmpty) {
            LabeledContent(
              ["tmdb": "TMDB", "imdb": "IMDb", "bangumi": "Bangumi"][source] ?? source,
              value: score + (votes.isEmpty ? "" : " · " + votes + " 人"))
          }
        }
        ForEach(rows, id: \.0) { key, label in
          LabeledContent(label, value: item.detail(key))
        }
      }
    }
  }
}

struct EpisodeSection: Identifiable {
  let id: String
  let items: [Clip]

  static func target(in rows: [Clip], from id: String, offset: Int) -> String? {
    guard let index = rows.firstIndex(where: { $0.id == id }) else { return nil }
    return rows[max(0, min(rows.count - 1, index + offset))].id
  }

  static func group(_ sorted: [Clip]) -> [Self] {
    let seasons = Dictionary(grouping: sorted, by: \.season)
    return seasons.keys.sorted { (Int($0) ?? -1, $0) < (Int($1) ?? -1, $1) }.map {
      Self(id: $0, items: seasons[$0] ?? [])
    }
  }
}

extension EpisodeSection {
  var title: String {
    if id.isEmpty { return "选集" }
    return Int(id) == 0 ? "特别篇" : "第 " + id + " 季"
  }

  static func progressLabel(for rows: [Clip]) -> String {
    let watched = rows.count(where: { $0.progress.watched })
    return "共 \(rows.count) 集 · 已看 \(watched) · 未看 \(rows.count - watched)"
  }

  // Keep the full version list for downloads and playback. Only collapse the visible rows.
  func representatives(currentID: String) -> [Clip] {
    var indices = [String: Int]()
    var rows = [Clip]()
    for item in items {
      guard !item.episode.isEmpty else {
        rows.append(item)
        continue
      }
      if let index = indices[item.episode] {
        let previous = rows[index]
        if item.id == currentID
          || (previous.id != currentID && !previous.playable && item.playable)
        {
          rows[index] = item
        }
      } else {
        indices[item.episode] = rows.count
        rows.append(item)
      }
    }
    return rows
  }
}

struct ClipProgress: View {
  let item: Clip

  var fraction: Double? {
    if item.progress.watched { return 1 }
    let duration = item.progress.duration > 0 ? item.progress.duration : item.measuredSeconds
    guard duration.isFinite, duration > 0, item.progress.position > 0 else { return nil }
    return min(1, item.progress.position / duration)
  }

  var label: String {
    if item.progress.watched { return "已看" }
    return item.progress.position > 0 ? "看到 " + clockText(item.progress.position) : "未看"
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(label).font(.caption).foregroundStyle(.secondary)
      if let fraction { MediaProgress(fraction) }
    }
  }
}

extension Clip {
  func detailImage(_ path: String, client: PlaybackClient) -> URL? {
    if path.hasPrefix("/images/"), !path.contains("..") {
      return URL(string: client.address)?.appending(path: path)
    }
    return Self.cachedArtwork(path, server: client.address)
  }

  static func cachedArtwork(_ path: String, server: String) -> URL? {
    let prefix = "https://image.tmdb.org/t/p/"
    guard path.hasPrefix(prefix), !path.contains("..") else { return nil }
    return URL(string: server)?.appending(path: "images/tmdb/" + path.dropFirst(prefix.count))
  }

  // Clearing the rail between episodes briefly shortens the detail scroll view.
  var relatedWorkKey: String {
    if !workKey.isEmpty { return workKey }
    return series.isEmpty ? id : series
  }

  static func relatedWorks(_ candidates: [Clip], excluding item: Clip) -> [Clip] {
    var seen = Set<String>()
    let interests = Set(item.detailTags.components(separatedBy: "、")).subtracting([""])
    return Array(
      candidates.filter { row in
        guard row.id != item.id, row.playable, row.title != item.title,
          item.series.isEmpty || item.series != row.series,
          item.externalID.isEmpty || item.provider != row.provider
            || item.externalID != row.externalID
        else { return false }
        return seen.insert(row.series.isEmpty ? row.title : row.series).inserted
      }.map { row in
        (row, interests.intersection(row.detailTags.components(separatedBy: "、")).count)
      }.sorted { $0.1 > $1.1 }.prefix(8).map { $0.0 })
  }
}

struct WorkExtras: View {
  let client: PlaybackClient
  let library: String
  let item: Clip
  var fetch:
    @MainActor (String, Mymedia_V1_CatalogRequest) async throws -> Mymedia_V1_CatalogResponse = {
      try await CatalogClient($0).fetch($1)
    }
  @State private var related: [Clip] = []

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      let photos =
        item.detail("gallery").components(separatedBy: .newlines)
        .compactMap { item.detailImage($0, client: client) }
      if !photos.isEmpty {
        Text("剧照").mediaSectionTitle()
        ScrollView(.horizontal) {
          LazyHStack {
            ForEach(photos.indices.prefix(12), id: \.self) { index in
              AsyncImage(url: photos[index]) { image in
                image.resizable().scaledToFit()
              } placeholder: {
                Color.secondary.opacity(0.1)
              }
              .frame(width: 256, height: 144).clipShape(RoundedRectangle(cornerRadius: 8))
            }
          }
        }
      }
      if !related.isEmpty {
        Text("相似作品").mediaSectionTitle()
        ScrollView(.horizontal, showsIndicators: false) {
          LazyHStack(alignment: .top, spacing: 14) {
            ForEach(related, id: \.id) { row in
              NavigationLink {
                ClipDetail(client: client, library: library, clip: row)
              } label: {
                VStack(alignment: .leading, spacing: 6) {
                  PosterCover(client: client, clip: row)
                  Text(row.series.isEmpty ? row.title : row.series)
                    .font(.subheadline.weight(.semibold)).lineLimit(1)
                  if !row.detailTags.isEmpty {
                    Text(row.detailTags).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                  }
                }.frame(width: 112, alignment: .leading)
              }.buttonStyle(MediaCardButtonStyle())
            }
          }.scrollTargetLayout().padding(.vertical, 4)
        }.scrollTargetBehavior(.viewAligned)
      }
    }.task(id: item.relatedWorkKey) {
      related = []
      let key = item.detail("genres").isEmpty ? "tags" : "genres"
      guard
        let value = item.detail(key).components(separatedBy: CharacterSet(charactersIn: "、,，/"))
          .first, !value.isEmpty
      else { return }
      var query = CatalogQuery(library: library, search: "", filter: "")
      query.rules[key] = value
      query.rules.order = "rating_desc"
      var request = query.request(after: "")
      var candidates = [Clip]()
      for _ in 0..<4 {
        guard
          let page = try? await fetch(client.address, request), !Task.isCancelled
        else { return }
        candidates.append(contentsOf: page.items)
        if page.next.isEmpty { break }
        request.after = page.next
      }
      related = Clip.relatedWorks(candidates, excluding: item)
    }
  }
}
