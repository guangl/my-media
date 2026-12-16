import SwiftUI

extension Mymedia_V1_CatalogItem {
  var display: String {
    title + (episode.isEmpty ? "" : " · S" + season + " E" + episode)
  }
  var hasPoster: Bool { thumbnail.hasPrefix("/images/posters/") }

  func artwork(width: Int) -> String {
    guard hasPoster else { return thumbnail }
    return thumbnail.replacingOccurrences(of: "-480-q82-v1.webp", with: "-\(width)-q82-v1.webp")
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
    ("classification", "分级"), ("distributors", "发行公司"),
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

  static func group(_ sorted: [Clip]) -> [Self] {
    let seasons = Dictionary(grouping: sorted, by: \.season)
    return seasons.keys.sorted { (Int($0) ?? -1, $0) < (Int($1) ?? -1, $1) }.map {
      Self(id: $0, items: seasons[$0] ?? [])
    }
  }
}

struct EpisodePicker: View {
  let client: PlaybackClient
  let episodes: [Clip]
  let currentID: String
  @Binding var selected: Clip?

  var body: some View {
    ForEach(EpisodeSection.group(episodes)) { season in
      Section(season.id.isEmpty ? "选集与版本" : "第 " + season.id + " 季") {
        ForEach(season.items, id: \.id) { row in
          Button {
            selected = row
          } label: {
            HStack {
              Image(systemName: currentID == row.id ? "checkmark.circle.fill" : "circle")
              if !row.thumbnail.isEmpty {
                Thumbnail(client: client, clip: row, width: 240)
                  .frame(width: 84, height: 54).clipShape(.rect(cornerRadius: 5))
              }
              VStack(alignment: .leading, spacing: 4) {
                if !row.episodeLabel.isEmpty { Text(row.episodeLabel).bold() }
                Text(URL(fileURLWithPath: row.path).lastPathComponent).font(.caption)
                  .lineLimit(2)
                ClipProgress(item: row)
                let summary = row.detail("episodeSummary")
                if !summary.isEmpty {
                  Text(summary).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                }
              }
            }
          }.disabled(!row.playable)
        }
      }
    }
  }
}

struct ClipProgress: View {
  let item: Clip

  var fraction: Double? {
    if item.progress.watched { return 1 }
    guard item.progress.duration > 0, item.progress.position > 0 else { return nil }
    return min(1, item.progress.position / item.progress.duration)
  }

  var label: String {
    if item.progress.watched { return "已看" }
    return item.progress.position > 0 ? "看到 " + clockText(item.progress.position) : "未看"
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(label).font(.caption).foregroundStyle(.secondary)
      if let fraction { ProgressView(value: fraction).accessibilityLabel("观看进度") }
    }
  }
}

extension Clip {
  func detailImage(_ path: String, client: PlaybackClient) -> URL? {
    if path.hasPrefix("/images/"), !path.contains("..") {
      return URL(string: client.address)?.appending(path: path)
    }
    guard path.hasPrefix("https://image.tmdb.org/t/p/") else { return nil }
    return URL(string: path)
  }

  func management(_ client: PlaybackClient, library: String) -> URL? {
    guard UUID(uuidString: library) != nil, UUID(uuidString: id) != nil else { return nil }
    return URL(string: client.address)?.appending(path: "catalog").appending(queryItems: [
      URLQueryItem(name: "library", value: library), URLQueryItem(name: "item", value: id),
    ])
  }

  static func relatedWorks(_ candidates: [Clip], excluding item: Clip) -> [Clip] {
    var seen = Set<String>()
    return Array(
      candidates.filter { row in
        guard row.id != item.id, row.playable, row.title != item.title,
          item.series.isEmpty || item.series != row.series,
          item.externalID.isEmpty || item.provider != row.provider
            || item.externalID != row.externalID
        else { return false }
        return seen.insert(row.series.isEmpty ? row.title : row.series).inserted
      }.prefix(8))
  }
}

struct WorkExtras: View {
  let client: PlaybackClient
  let library: String
  let item: Clip
  @State private var related: [Clip] = []

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      if let address = item.management(client, library: library) {
        Link("编辑元数据与重新刮削", destination: address)
      }
      let photos =
        ([item.detail("still")] + item.detail("gallery").components(separatedBy: .newlines))
        .compactMap { item.detailImage($0, client: client) }
      if !photos.isEmpty {
        Text("剧照").font(.headline)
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
        Text("相似作品").font(.headline)
        ForEach(related, id: \.id) { row in
          NavigationLink(row.title) {
            ClipDetail(client: client, library: library, clip: row)
          }
        }
      }
    }.task(id: item.id) {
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
          let page = try? await StatusClient.client(client.address).catalog(request: request).result
            .get(), !Task.isCancelled
        else { return }
        candidates.append(contentsOf: page.items)
        related = Clip.relatedWorks(candidates, excluding: item)
        if page.next.isEmpty || related.count >= 8 { break }
        request.after = page.next
      }
    }
  }
}
