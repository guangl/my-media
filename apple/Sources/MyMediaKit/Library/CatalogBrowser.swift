import SwiftUI

struct CatalogQuery: Hashable {
  let library: String
  let search: String
  let filter: String
  var allLibraries = false
  var group = ""
  var rules = CatalogRules()

  func request(after cursor: String) -> Mymedia_V1_CatalogRequest {
    var request = Mymedia_V1_CatalogRequest()
    request.skipStats = true
    request.includeProgress = true
    request.libraryID = allLibraries ? "" : library
    request.allLibraries = allLibraries
    request.searchGroup = group
    if !allLibraries {
      if group.isEmpty { request.sort = rules.order }
      request.criteria = rules.values.keys.sorted().map { key in
        var field = Mymedia_V1_FieldValue()
        field.key = key
        field.value = rules[key]
        return field
      }
    }
    request.query = search
    request.filter = filter
    request.after = cursor
    return request
  }
}

struct CatalogPages {
  private var cursors = [""]
  // Reuse the same permutation on back navigation and after playback.
  private let shuffleStart =
    "random-" + UUID().uuidString.replacingOccurrences(of: "-", with: "").prefix(16) + ":"

  func request(_ query: CatalogQuery) -> Mymedia_V1_CatalogRequest {
    var request = query.request(after: cursor)
    if request.sort == "random" && cursor.isEmpty { request.after = String(shuffleStart) }
    return request
  }

  private(set) var items: [Clip] = []
  private(set) var next = ""
  private(set) var literalSearch = false
  var number: Int { cursors.count }
  var cursor: String { cursors.last ?? "" }

  mutating func move(back: Bool) {
    if back {
      guard number > 1 else { return }
      cursors.removeLast()
    } else {
      guard !next.isEmpty else { return }
      cursors.append(next)
    }
    items = []
    next = ""
  }

  mutating func receive(_ page: Mymedia_V1_CatalogResponse) {
    literalSearch = page.literalSearch
    items = page.items
    next = page.next
  }
}

struct CatalogBrowser: View {
  @Environment(\.colorScheme) private var scheme
  let client: PlaybackClient
  let kind: String
  let query: CatalogQuery
  var smartList = false
  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.cinemaStyle) private var style
  @Environment(\.themeStore) private var theme
  @State private var overrideLayout: String?
  private var mode: String { overrideLayout ?? style.layout }
  private var grid: Bool { mode == "网格" }
  @State var pages = CatalogPages()
  @State private var summaries: [String: WorkSummary] = [:]
  @State var layout = PosterLayout()
  @State private var editingLayout = false
  private var layoutKey: String { PosterLayout.key(client.address, library: query.library) }
  @State private var failed = false
  @State var loading = true
  @State private var retry = 0
  @State private var sets: MovieSets?
  @State private var mergeSets: Bool?
  private var showsSets: Bool {
    kind == "movie" && !query.allLibraries && query.search.isEmpty && query.filter.isEmpty
      && query.rules.values.isEmpty
  }
  private var mergeKey: String { "MyMedia.mergeSets." + client.address + "/" + query.library }
  private var merged: Bool { mergeSets ?? sets?.collapsed ?? false }

  var body: some View {
    let wall = sets?.wall(pages.items, merge: merged) ?? MovieSets.Wall(clips: pages.items)
    VStack {
      HStack {
        if pages.number > 1 || !pages.next.isEmpty {
          Button("上一页", systemImage: "chevron.left") { move(back: true) }.labelStyle(.iconOnly)
            .disabled(loading || pages.number == 1)
          Text("第 \(pages.number) 页").monospacedDigit()
          Button("下一页", systemImage: "chevron.right") { move(back: false) }.labelStyle(.iconOnly)
            .disabled(pages.next.isEmpty)
        } else if !loading && !failed {
          Text("共 \(wall.count) 项").font(.subheadline).foregroundStyle(.secondary)
        }
        Spacer()
        if let sets, !sets.visible.isEmpty {
          MovieSetMenu(client: client, sets: sets, key: mergeKey, override: $mergeSets)
        }
        if !query.allLibraries {
          Button("本库海报墙", systemImage: "slider.horizontal.3") { editingLayout = true }
            .labelStyle(.iconOnly)
        }
        Menu("显示布局", systemImage: grid ? "square.grid.2x2" : "list.bullet") {
          ForEach(["网格", "列表", "详情"], id: \.self) { value in
            Button(value) {
              if let theme {
                var settings = theme.settings
                settings.layout = value
                theme.save(settings, enabled: theme.enabled)
              } else {
                overrideLayout = value
              }
            }
          }
        }.labelStyle(.iconOnly)
      }.padding(.horizontal).buttonStyle(.borderless).frame(minHeight: 44)
      if !loading && !failed && pages.literalSearch {
        Text("当前仅按原文匹配。可缩小搜索范围，或稍后再试拼音搜索。")
          .font(.caption).foregroundStyle(.secondary)
      }
      if loading {
        ProgressView().frame(maxHeight: .infinity)
      } else if failed {
        Button("读取片库失败，重试") {
          loading = true
          retry += 1
        }.frame(maxHeight: .infinity)
      } else if pages.items.isEmpty {
        ContentUnavailableView(
          "暂无匹配条目", systemImage: "film.stack",
          description: Text("请检查扫描结果，或更换搜索词和状态。"))
      } else {
        ScrollView {
          let profiles = Favorite.matches(query.search, group: query.group, clips: pages.items)
          if !profiles.isEmpty {
            ScrollView(.horizontal) {
              HStack {
                ForEach(profiles, id: \.self) { person in
                  NavigationLink {
                    CreditProfile(store: ShelfStore.shared(client), person: person)
                  } label: {
                    Label(
                      person.displayName,
                      systemImage: person.kind == "person" ? "person.crop.circle" : "theatermasks")
                  }.buttonStyle(.bordered)
                }
              }.padding(.horizontal)
            }
          }
          if wall.count == 0, let sets {
            NavigationLink("本页影片已并入其他页的合集，查看全部合集") {
              MovieSetDirectory(client: client, groups: sets.visible)
            }.padding()
          }
          LazyVGrid(
            columns: layout.columns(
              grid: grid, spacing: CGFloat(style.spacing), themeWidth: style.posterWidth),
            spacing: CGFloat(style.spacing)
          ) {
            ForEach(wall.groups) { group in
              NavigationLink {
                MovieSetView(client: client, group: group)
              } label: {
                MovieSetCard(group: group, grid: grid)
              }.buttonStyle(.plain)
            }
            ForEach(wall.clips, id: \.id) { clip in
              NavigationLink {
                let source = clip.libraryID.isEmpty ? query.library : clip.libraryID
                let type = clip.libraryKind.isEmpty ? kind : clip.libraryKind
                if ["music", "novel", "comic"].contains(type) {
                  LocalIndex(client: client, library: source, item: clip, kind: type)
                } else {
                  ClipDetail(client: client, library: source, clip: clip)
                }
              } label: {
                card(clip)
              }.buttonStyle(.plain)
            }
          }.padding()
        }.id(pages.cursor)
      }
    }
    .background { Wallpaper() }
    .sheet(isPresented: $editingLayout) { PosterSettings(layout: $layout) }
    .onAppear {
      if !query.allLibraries { layout = PosterLayout.read(layoutKey) }
    }
    .task(id: showsSets) {
      guard showsSets else { return }
      mergeSets = UserDefaults.standard.object(forKey: mergeKey) as? Bool
      let result = try? await client.movieSets(query.library)
      if !Task.isCancelled { sets = result }
    }
    .task(id: layout.fields.contains(.episodes) ? pages.items.map(\.id) : []) {
      guard !query.allLibraries && !pages.items.isEmpty && layout.fields.contains(.episodes) else {
        return
      }
      let result = try? await WorkSummary.read(
        client, library: query.library, ids: pages.items.map(\.id))
      if !Task.isCancelled { summaries = result ?? [:] }
    }
    .onChange(of: layout) { if !query.allLibraries { layout.write(layoutKey) } }
    .task(id: smartList && scenePhase == .active && pages.number == 1 && !loading && !failed) {
      guard smartList, scenePhase == .active, pages.number == 1, !loading, !failed else { return }
      await refreshSmartList {
        let request = pages.request(query)
        let page = try await StatusClient.client(client.address).catalog(request: request).result
          .get()
        try Task.checkCancellation()
        if pages.number == 1 && !loading { pages.receive(page) }
      }
    }
    .task(id: [pages.number, retry]) {
      // Re-read the current page when returning from details or playback.
      let background = !loading
      guard !failed || loading else { return }
      do {
        if !query.search.isEmpty && pages.number == 1 {
          try await Task.sleep(for: .milliseconds(250))
        }
        let request = pages.request(query)
        let result = try await StatusClient.client(client.address).catalog(request: request).result
          .get()
        try Task.checkCancellation()
        pages.receive(result)
        failed = false
      } catch {
        guard !Task.isCancelled else { return }
        failed = !background
      }
      loading = false
    }
  }

  private func move(back: Bool) {
    pages.move(back: back)
    loading = true
  }

  private func card(_ clip: Clip) -> some View {
    let stack =
      grid ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 14))
    return stack {
      if grid && layout.above { caption(clip) }
      Thumbnail(client: client, clip: clip, width: grid ? 480 : 240)
        .aspectRatio(clip.hasPoster ? 2 / 3 : 16 / 9, contentMode: .fit)
        .frame(width: grid ? nil : (clip.hasPoster ? 64 : 112)).clipShape(
          .rect(cornerRadius: CGFloat(style.radius)))
      if !grid || !layout.above { caption(clip) }
    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
  }

  @ViewBuilder private func quality(_ clip: Clip) -> some View {
    if layout.fields.contains(.technical), !clip.technical.isEmpty {
      let badges = ["8K", "4K", "2160P", "1080P", "HDR", "DOLBY VISION"].filter {
        clip.technical.uppercased().contains($0)
      }
      if !badges.isEmpty {
        Text(badges.joined(separator: " · ")).font(.caption.bold()).padding(4)
          .background(.secondary.opacity(0.15), in: RoundedRectangle(cornerRadius: 5))
      }
    }
  }

  private func caption(_ clip: Clip) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      if query.allLibraries { Text(clip.libraryName).font(.caption).foregroundStyle(.secondary) }
      if clip.favorite {
        Label("已收藏", systemImage: "heart.fill").font(.caption).foregroundStyle(.pink)
      }
      quality(clip)
      if layout.fields.contains(.title) {
        Text(query.group == "work" && !clip.series.isEmpty ? clip.series : clip.display)
          .font(.headline).lineLimit(2)
      }
      if mode == "详情" {
        Text(clip.summary).lineLimit(4)
        Text(clip.technical).font(.caption)
      }
      if layout.fields.contains(.episodes), let text = summaries[clip.id]?.caption, !text.isEmpty {
        Text(text).font(.caption).foregroundStyle(.secondary)
      }
      let details = clip.matchDetails(query.group)
      if !details.isEmpty { Text(details).font(.caption).lineLimit(3) }
      let extras = layout.details(clip)
      if !extras.isEmpty {
        Text(extras).font(.subheadline).foregroundStyle(.secondary).lineLimit(3)
      }
      if layout.fields.contains(.progress) && (clip.progress.position > 0 || clip.progress.watched)
        && !["music", "novel", "comic"].contains(clip.libraryKind)
      {
        ClipProgress(item: clip)
      }
      if !clip.reason.isEmpty || layout.fields.contains(.technical) {
        Text(clip.reason.isEmpty ? clip.technical : clip.reason)
          .font(.caption).foregroundStyle(.secondary).lineLimit(2)
      }
    }
  }
}

/// Keep the last good page visible across temporary network failures.
@MainActor
func refreshSmartList(every interval: Duration = .seconds(30), update: () async throws -> Void)
  async
{
  while !Task.isCancelled {
    do {
      try await Task.sleep(for: interval)
      try Task.checkCancellation()
      try await update()
    } catch is CancellationError {
      return
    } catch {
      continue
    }
  }
}

struct Thumbnail: View {
  let client: PlaybackClient
  let clip: Clip
  var width = 480
  var fill = false
  var body: some View {
    ZStack {
      Color.indigo.opacity(0.2)
      if !clip.thumbnail.isEmpty {
        let url = URL(string: client.address)?.appending(path: clip.artwork(width: width))
        AsyncImage(url: url) { image in
          image.resizable().aspectRatio(contentMode: fill ? .fill : .fit)
        } placeholder: {
          Image(systemName: "film")
        }
      } else {
        Image(systemName: "film").font(.title2)
      }
    }
  }
}
