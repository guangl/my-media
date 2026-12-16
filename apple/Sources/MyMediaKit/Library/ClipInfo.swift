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
    let origin = ["country", "language", "classification", "status"].map { detail($0) }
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

struct EpisodePicker<Controls: View>: View {
  let client: PlaybackClient
  let episodes: [Clip]
  let current: Clip
  @Binding var selected: Clip?
  let resume: Clip?
  @ViewBuilder let controls: () -> Controls
  @State private var centered: String?
  #if os(macOS)
    @State private var quick = false
    @FocusState private var focus: String?
    @State private var width: CGFloat = 200
  #else
    @State private var width: CGFloat = 154
  #endif

  var body: some View {
    let groups = EpisodeSection.group(episodes)
    if let season = groups.first(where: { $0.id == current.season }) ?? groups.first {
      let rows = season.representatives(currentID: current.id)
      VStack(alignment: .leading, spacing: 14) {
        HStack {
          if groups.count > 1 {
            Menu(season.title) {
              ForEach(groups) { group in
                Button(group.title) {
                  selected = group.id == resume?.season ? resume : group.items.first
                }
              }
            }.fixedSize()
          } else {
            Text(season.title).font(.headline)
          }
          Text("共 \(rows.count) 集").font(.subheadline).foregroundStyle(.secondary)
          Spacer()
          #if os(macOS)
            if !current.episode.isEmpty {
              Button("快速选集") { quick = true }
            }
            Button("上一页", systemImage: "chevron.left") { move(-4, rows: rows) }
              .labelStyle(.iconOnly)
            Button("下一页", systemImage: "chevron.right") { move(4, rows: rows) }
              .labelStyle(.iconOnly)
            controls()
          #endif
        }
        ScrollView(.horizontal, showsIndicators: false) {
          LazyHStack(alignment: .top, spacing: 12) {
            ForEach(rows, id: \.id) { row in
              episodeButton(row)
                #if os(macOS)
                  .focused($focus, equals: row.id)
                  .onKeyPress(.leftArrow) {
                    move(-1, rows: rows, from: row.id)
                    return .handled
                  }
                  .onKeyPress(.rightArrow) {
                    move(1, rows: rows, from: row.id)
                    return .handled
                  }
                #endif
                .id(row.id)
            }
          }.scrollTargetLayout().padding(4)
        }
        .onGeometryChange(for: CGFloat.self) {
          $0.size.width
        } action: { space in
          #if os(macOS)
            width = max(140, (space - 56) / 5)
          #else
            width = min(240, max(120, (space - 32) / 2))
          #endif
        }
        .scrollPosition(id: $centered, anchor: .center)
        .onChange(of: current.id, initial: true) { centered = current.id }
        if let resume, resume.id != current.id {
          Button("回到续播集", systemImage: "arrow.uturn.backward") { selected = resume }
        }
      }
      #if os(macOS)
        .sheet(isPresented: $quick) {
          QuickEpisodes(
            client: client, episodes: episodes, current: current, playing: false, resume: resume
          ) {
            selected = $0
          }
        }
      #endif
    }
  }

  #if os(macOS)
    private func move(_ offset: Int, rows: [Clip], from: String? = nil) {
      guard
        let target = EpisodeSection.target(
          in: rows, from: from ?? centered ?? current.id, offset: offset)
      else { return }
      centered = target
      if from != nil { focus = target }
    }
  #endif

  private func episodeButton(_ row: Clip) -> some View {
    let active = current.id == row.id
    #if os(macOS)
      let title = row.detail("episodeTitle")
      let number = row.episode.isEmpty ? row.title : "第 " + row.episode + " 集"
    #endif
    return Button {
      selected = row
    } label: {
      VStack(alignment: .leading, spacing: 8) {
        still(row, width: width)
          .overlay {
            if active { RoundedRectangle(cornerRadius: 10).stroke(.tint, lineWidth: 3) }
          }
        #if os(iOS)
          Text(row.episodeCaption).font(.subheadline.weight(.medium))
            .multilineTextAlignment(.leading).lineLimit(2, reservesSpace: true)
        #else
          Text(title.isEmpty ? number : title).bold().lineLimit(1)
            .foregroundStyle(active ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
          Text(title.isEmpty ? row.episodeDuration : number)
            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
        #endif
      }.frame(width: width, alignment: .leading)
    }.buttonStyle(.plain)
      .accessibilityAddTraits(active ? .isSelected : [])
      .accessibilityValue(ClipProgress(item: row).label)
      .accessibilityHint(row.episodeBlock ?? "选择后可在顶部播放")
  }

  private func episodeFallback(_ row: Clip) -> some View {
    CinemaImage(client: client, item: row, width: 480)
      #if os(iOS)
        .overlay(alignment: .bottomLeading) {
          if !row.episode.isEmpty {
            Text("第 " + row.episode + " 集").font(.caption.bold()).foregroundStyle(.white)
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(.black.opacity(0.65), in: Capsule()).padding(7)
            .accessibilityHidden(true)
          }
        }
      #endif
  }

  private func still(_ row: Clip, width: CGFloat) -> some View {
    Group {
      if let url = row.detailImage(row.detail("still"), client: client) {
        AsyncImage(url: url) { phase in
          if let image = phase.image {
            image.resizable().scaledToFill()
          } else {
            episodeFallback(row)
          }
        }
      } else {
        episodeFallback(row)
      }
    }.frame(width: width, height: width * 9 / 16)
      .overlay(alignment: .bottom) {
        if !row.progress.watched, let progress = ClipProgress(item: row).fraction {
          ProgressView(value: progress).progressViewStyle(.linear)
        }
      }
      .overlay(alignment: .topTrailing) {
        let local = row.downloaded(on: client)
        if !row.playable || local {
          Text(row.playable ? "已下载" : "不可播放")
            .font(.caption.bold()).foregroundStyle(.white)
            .padding(5).background(.black.opacity(0.7), in: .rect(cornerRadius: 5)).padding(5)
        } else if !row.progress.watched && row.progress.position <= 0 {
          Path { path in
            path.move(to: .zero)
            path.addLine(to: CGPoint(x: 22, y: 0))
            path.addLine(to: CGPoint(x: 22, y: 22))
            path.closeSubpath()
          }.fill(.orange).frame(width: 22, height: 22)
        }
      }.clipShape(.rect(cornerRadius: 10))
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
      try await StatusClient.client($0).catalog(request: $1).result.get()
    }
  @State private var related: [Clip] = []

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      let photos =
        item.detail("gallery").components(separatedBy: .newlines)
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
              }.buttonStyle(.plain)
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
