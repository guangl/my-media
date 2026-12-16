import SwiftUI

extension ThemeStore {
  func setCatalogLayout(_ value: String) {
    var updated = settings
    updated.layout = value
    save(updated, enabled: enabled)
  }
}

struct CatalogBrowser: View {
  @Environment(\.colorScheme) private var scheme
  let client: PlaybackClient
  let kind: String
  let query: CatalogQuery
  var smartList = false
  var phoneRules: Binding<CatalogRules>?
  var editFilters: (() -> Void)?
  var sectionName: String = ""
  var sectionCount: String?
  var expanded = false
  var phoneSearch = false
  @State private var moreFailed = false
  @State private var nextRequest = ""
  private var embedded: Bool { phoneRules != nil }
  private var showsStatus: Bool {
    embedded && layout.fields.contains(.progress) && ["movie", "anime", "series"].contains(kind)
  }
  private var needsSummaries: Bool {
    if phoneSearch { return query.group != "episode" }
    if expanded && query.group == "work" { return true }
    return !query.allLibraries && (layout.fields.contains(.episodes) || (showsStatus && kind != "movie"))
  }
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
  #else
    private var compact: Bool { false }
  #endif
  private var columns: [GridItem] {
    (phoneSearch ? PosterLayout() : layout).columns(
      grid: grid, spacing: CGFloat(style.spacing), themeWidth: style.posterWidth, compact: compact)
  }
  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.cinemaStyle) private var style
  @Environment(\.themeStore) private var theme
  @State private var overrideLayout: String?
  private var mode: String {
    #if os(iOS)
      "网格"
    #else
      overrideLayout ?? style.layout
    #endif
  }
  private var grid: Bool { mode == "网格" }
  @State var pages = CatalogPages()
  @State private var summaries: [String: WorkSummary] = [:]
  @State var layout = PosterLayout()
  @State private var editingLayout = false
  private var layoutKey: String { PosterLayout.key(client.address, library: query.library) }
  @State private var failed = false
  @State var loading = true
  @State private var retry = 0
  @State var sets: MovieSets?
  @State private var mergeSets: Bool?
  private var showsSets: Bool {
    kind == "movie" && !query.allLibraries && query.search.isEmpty && query.filter.isEmpty
      && query.rules.values.isEmpty
  }
  private var mergeKey: String { "MyMedia.mergeSets." + client.address + "/" + query.library }
  private var merged: Bool { mergeSets ?? sets?.collapsed ?? false }

  var body: some View {
    let wall = sets?.wall(pages.items, merge: merged) ?? MovieSets.Wall(clips: pages.items)
    Group {
      if expanded && !["music", "novel", "comic"].contains(kind) {
        libraryGrid(wall)
      } else if expanded {
        ScrollView { browser(wall) }
      } else {
        browser(wall)
      }
    }
    .background { if !embedded { Wallpaper() } }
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
    .task(id: needsSummaries ? pages.items.map(\.id) : []) {
      guard needsSummaries && !pages.items.isEmpty else {
        return
      }
      let targets = pages.items.filter { !phoneSearch || !$0.episode.isEmpty }
      let libraries = Dictionary(grouping: targets) {
        $0.libraryID.isEmpty ? query.library : $0.libraryID
      }
      for (library, clips) in libraries {
        let ids = clips.map(\.id)
        let pending = ids.filter { summaries[$0] == nil }
        let batchIDs = pending.isEmpty ? ids : pending
        for start in stride(from: 0, to: batchIDs.count, by: 50) {
          let batch = Array(batchIDs[start...].prefix(50))
          let result = try? await WorkSummary.read(client, library: library, ids: batch)
          guard !Task.isCancelled else { return }
          if let result { summaries.merge(result) { _, latest in latest } }
        }
      }
    }
    .task(id: nextRequest) {
      let cursor = nextRequest
      guard embedded || phoneSearch, !cursor.isEmpty, cursor == pages.next else { return }
      do {
        let page = try await fetch(query.request(after: cursor))
        pages.append(page, after: cursor)
      } catch {
        guard !Task.isCancelled else { return }
        moreFailed = true
      }
      nextRequest = ""
    }
    .onChange(of: layout) { if !query.allLibraries { layout.write(layoutKey) } }
    .task(id: smartList && scenePhase == .active && pages.number == 1 && !loading && !failed) {
      guard smartList, scenePhase == .active, pages.number == 1, !loading, !failed else { return }
      await refreshSmartList {
        try await reload()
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
        try await reload()
        failed = false
      } catch {
        guard !Task.isCancelled else { return }
        failed = !background
      }
      loading = false
    }
  }

  private func libraryGrid(_ wall: MovieSets.Wall) -> some View {
    var row = HomeRow(.recent)
    row.title = sectionName
    let items = wall.clips.map { clip in
      var item = clip
      if query.group == "work" && !item.series.isEmpty { item.title = item.series }
      return item
    }
    let retryAction: (() -> Void)? = (failed || moreFailed) ? { retryLibrary() } : nil
    let grid = ShelfPosterGrid(
      row: row, store: ShelfStore.shared(client), items: items,
      loading: loading || !pages.next.isEmpty, library: query.library,
      summaries: summaries, groups: wall.groups,
      retry: retryAction
    )
    return grid.toolbar { ToolbarItem(placement: .primaryAction) { HStack { controls } } }
    // Build the alphabetical index across the entire library, including later batches.
    .onChange(of: pages.next, initial: true) {
      if !pages.next.isEmpty { nextRequest = pages.next }
    }
  }

  private func retryLibrary() {
    if moreFailed {
      moreFailed = false
      nextRequest = pages.next
    } else {
      loading = true
      retry += 1
    }
  }

  @ViewBuilder private var controls: some View {
    if let sets, !sets.visible.isEmpty {
      MovieSetMenu(client: client, sets: sets, key: mergeKey, override: $mergeSets)
    }
    if let phoneRules {
      Menu("显示与筛选", systemImage: "slider.horizontal.3") {
        Button("筛选与智能列表") { editFilters?() }
        Picker("状态", selection: phoneRules.state) {
          Text("全部状态").tag("")
          if ["music", "novel", "comic"].contains(kind) {
            Text("已索引").tag("indexed")
          } else {
            Text("已匹配").tag("ready")
            Text("待核对").tag("review")
          }
          Text("暂不可用").tag("offline")
          Text("缺失").tag("missing")
          Text("异常").tag("error")
        }
        if !expanded { options }
      }.labelStyle(.iconOnly)
    } else {
      options
    }
  }

  private func browser(_ wall: MovieSets.Wall) -> some View {
    VStack {
      if !phoneSearch {
        HStack {
          if embedded {
            Text(sectionName).font(.headline)
            if let sectionCount, query.filter.isEmpty && query.rules.values.isEmpty {
              Text(sectionCount).font(.subheadline).foregroundStyle(.secondary)
            }
          } else if pages.number > 1 || !pages.next.isEmpty {
            Button("上一页", systemImage: "chevron.left") { move(back: true) }.labelStyle(.iconOnly)
              .disabled(loading || pages.number == 1)
            Text("第 \(pages.number) 页").monospacedDigit()
            Button("下一页", systemImage: "chevron.right") { move(back: false) }.labelStyle(.iconOnly)
              .disabled(pages.next.isEmpty)
          } else if !loading && !failed {
            Text("共 \(wall.count) 项").font(.subheadline).foregroundStyle(.secondary)
          }
          Spacer()
          controls
        }.padding(.horizontal).buttonStyle(.borderless).frame(minHeight: 44)
      }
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
        if phoneSearch {
          ScrollView {
            results(wall)
            moreResults
          }.scrollDismissesKeyboard(.immediately)
        } else if embedded {
          results(wall)
          moreResults
        } else {
          ScrollView { results(wall) }.id(pages.cursor)
        }
      }
    }
  }

  @ViewBuilder private var moreResults: some View {
    if !pages.next.isEmpty {
      if moreFailed {
        Button("加载失败，重试") { moreFailed = false }
      } else {
        ProgressView()
          .frame(maxWidth: .infinity, minHeight: 44)
          .onGeometryChange(for: Bool.self) { proxy in
            // A fast scroll can pass the footer into the next library between frames.
            guard let viewport = proxy.bounds(of: .scrollView) else { return false }
            return viewport.maxY >= -viewport.height
          } action: { nearEnd in
            if nearEnd { nextRequest = pages.next }
          }
          .id(pages.next)
      }
    }
  }

  private func fetch(_ request: Mymedia_V1_CatalogRequest) async throws -> Mymedia_V1_CatalogResponse {
    let page = try await StatusClient.client(client.address).catalog(request: request).result.get()
    try Task.checkCancellation()
    return page
  }

  private func reload() async throws {
    // Keep the old wall in place until all previously visible batches are ready.
    let count = pages.batchCount
    var updated = pages
    updated.receive(try await fetch(pages.request(query)))
    while updated.batchCount < count && !updated.next.isEmpty {
      let cursor = updated.next
      let page = try await fetch(query.request(after: cursor))
      updated.append(page, after: cursor)
    }
    if pages.batchCount == count { pages = updated }
  }

  @ViewBuilder private var options: some View {
    if !query.allLibraries {
      Button("本库海报墙", systemImage: "slider.horizontal.3") { editingLayout = true }
        .labelStyle(.iconOnly)
    }
    #if os(macOS)
      Menu("显示布局", systemImage: grid ? "square.grid.2x2" : "list.bullet") {
        ForEach(["网格", "列表", "详情"], id: \.self) { value in
          Button(value) {
            if let theme { theme.setCatalogLayout(value) } else { overrideLayout = value }
          }
        }
      }.labelStyle(.iconOnly)
    #endif
  }

  @ViewBuilder private func results(_ wall: MovieSets.Wall) -> some View {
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
      columns: columns,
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
            ClipDetail(
              client: client, library: source, clip: clip, exactEpisode: query.group == "episode")
          }
        } label: {
          if phoneSearch && !["music", "novel", "comic"].contains(
            clip.libraryKind.isEmpty ? kind : clip.libraryKind)
          {
            searchPoster(clip)
          } else {
            card(clip)
          }
        }.buttonStyle(.plain)
      }
    }.padding(.horizontal, embedded && !compact ? Cinema.inset : 16).padding(
      .vertical, embedded ? 0 : 16)
  }

  private func searchPoster(_ clip: Clip) -> some View {
    var item = clip
    if !item.series.isEmpty { item.title = item.series }
    let summary = summaries[item.id]
    return HomeTile(
      item: item, client: client, resume: false, libraryWork: query.group != "episode",
      summary: summary, status: LibraryViewingStatus.status(for: item, summary: summary),
      saved: item.favorite)
  }

  private func move(back: Bool) {
    pages.move(back: back)
    loading = true
  }

}

extension CatalogBrowser {
  fileprivate func card(_ clip: Clip) -> some View {
    let stack =
      grid
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 7))
      : AnyLayout(HStackLayout(spacing: 14))
    return stack {
      if grid && layout.above { caption(clip) }
      Group {
        if grid {
          PosterCover(client: client, clip: clip)
        } else {
          Thumbnail(client: client, clip: clip, width: 240)
            .aspectRatio(clip.hasPoster ? PosterLayout.aspect : 16 / 9, contentMode: .fit)
            .frame(width: clip.hasPoster ? 64 : 112)
            .clipShape(.rect(cornerRadius: CGFloat(style.radius)))
        }
      }.overlay(alignment: .topTrailing) {
        if showsStatus, let status = LibraryViewingStatus.status(for: clip, summary: summaries[clip.id]) {
          Text(status.rawValue)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 7).padding(.vertical, 4)
            .background(status == .finished ? Color(red: 0.10, green: 0.38, blue: 0.32)
              : status == .watching ? .indigo : .black.opacity(0.72), in: Capsule())
            .padding(6)
        }
      }
      if !grid || !layout.above { caption(clip) }
    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
  }

  @ViewBuilder fileprivate func quality(_ clip: Clip) -> some View {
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

  fileprivate func caption(_ clip: Clip) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      if query.allLibraries { Text(clip.libraryName).font(.caption).foregroundStyle(.secondary) }
      if clip.favorite {
        Label("已收藏", systemImage: "heart.fill").font(.caption).foregroundStyle(.pink)
      }
      quality(clip)
      if layout.fields.contains(.title) {
        Text(query.group == "work" && !clip.series.isEmpty ? clip.series : clip.display)
          .font(grid ? .subheadline.weight(.semibold) : .headline).lineLimit(grid ? 1 : 2)
      }
      if mode == "详情" {
        Text(clip.summary).lineLimit(4)
        Text(clip.technical).font(.caption)
      }
      if !embedded, layout.fields.contains(.episodes), let text = summaries[clip.id]?.caption, !text.isEmpty {
        Text(text).font(.caption).foregroundStyle(.secondary)
      }
      let details = clip.matchDetails(query.group)
      if !details.isEmpty { Text(details).font(.caption).lineLimit(3) }
      let counts = embedded && layout.fields.contains(.episodes)
        ? summaries[clip.id]?.posterCaption : nil
      let extras = [layout.details(clip), counts ?? ""].filter { !$0.isEmpty }
        .joined(separator: " · ")
      if !extras.isEmpty {
        Text(extras).font(embedded ? .caption : .subheadline).foregroundStyle(.secondary).lineLimit(
          embedded && grid ? 2 : 3)
      }
      if layout.fields.contains(.progress) && (clip.progress.position > 0 || clip.progress.watched)
        && (!showsStatus || (clip.series.isEmpty && !clip.progress.watched))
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

struct PosterCover: View {
  @Environment(\.cinemaStyle) private var style
  let client: PlaybackClient
  let clip: Clip

  var body: some View {
    Rectangle().fill(.primary.opacity(0.06))
      .aspectRatio(PosterLayout.aspect, contentMode: .fit)
      .overlay { Thumbnail(client: client, clip: clip, width: 480, fill: true) }
      .clipShape(.rect(cornerRadius: CGFloat(style.radius)))
      .shadow(color: .black.opacity(0.14), radius: 5, y: 2)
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
