import MyMediaUI
import SwiftUI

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
  @State private var previewFailed = false
  @State private var moreFailed = false
  @State private var nextRequest = ""
  #if os(macOS)
    @Environment(\.catalogLocations) private var locations
    @State private var position = ScrollPosition(idType: String.self)
    @State private var restored = false
  #endif
  var embedded: Bool {
    #if os(macOS)
      false
    #else
      phoneRules != nil
    #endif
  }
  var showsStatus: Bool {
    layout.fields.contains(.progress) && ["movie", "anime", "series"].contains(kind)
  }
  private var needsSummaries: Bool {
    if phoneSearch { return query.group != "episode" }
    if expanded && query.group == "work" { return true }
    return !query.allLibraries
      && (layout.fields.contains(.episodes) || (showsStatus && kind != "movie"))
  }
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
  #else
    private var compact: Bool { false }
  #endif
  private var columns: [GridItem] {
    (phoneSearch ? PosterLayout() : layout).columns(
      grid: true, spacing: CGFloat(style.spacing), themeWidth: style.posterWidth, compact: compact)
  }
  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.cinemaStyle) private var style
  @State var pages = CatalogPages()
  @State private(set) var summaries: [String: WorkSummary] = [:]
  var layout = PosterLayout()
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
    let items = query.wallItems(pages.items, kind: kind)
    let wall = sets?.wall(items, merge: merged) ?? MovieSets.Wall(clips: items)
    Group {
      if expanded && !["music", "novel", "comic"].contains(kind) {
        libraryGrid(wall)
      } else if expanded {
        ScrollView { browser(wall) }
      } else {
        browser(wall)
      }
    }
    #if os(macOS)
      .background(Cinema.surface(scheme))
    #else
      .background { if !embedded { Wallpaper() } }
    #endif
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
      let targets = items.filter { !phoneSearch || !$0.episode.isEmpty }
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
      guard !cursor.isEmpty, cursor == pages.next else { return }
      do {
        let page = try await fetch(query.request(after: cursor))
        pages.append(page, after: cursor)
      } catch {
        guard !Task.isCancelled else { return }
        moreFailed = true
      }
      nextRequest = ""
    }
    .task(id: smartList && scenePhase == .active && pages.number == 1 && !loading && !failed) {
      guard smartList, scenePhase == .active, pages.number == 1, !loading, !failed else { return }
      await refreshSmartList {
        try await reload()
      }
    }
    .task(id: pages.items.first?.id, priority: .utility) {
      guard !expanded, let base = URL(string: client.address), query.search.isEmpty else { return }
      let urls = items.prefix(18).filter { !$0.thumbnail.isEmpty }.map {
        base.appending(path: $0.artwork(width: 480))
      }
      await prefetchArtwork(urls, pixels: 720)
    }
    .task(id: [pages.number, retry]) {
      // Re-read the current page when returning from details or playback.
      if loading, pages.number == 1, pages.items.isEmpty,
        let cached = CatalogPreviewStore.shared.read(endpoint: client.address, query: query)
      {
        pages.receive(cached)
        loading = false
      }
      let background = !loading
      previewFailed = false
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
        previewFailed = background && !pages.items.isEmpty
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
      Menu("筛选", systemImage: "slider.horizontal.3") {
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
      }.labelStyle(.iconOnly)
    }
  }

}

extension CatalogBrowser {
  private var catalogPlaceholder: some View {
    ScrollView {
      LazyVGrid(columns: columns, spacing: CGFloat(style.spacing)) {
        ForEach(0..<18, id: \.self) { _ in
          VStack(alignment: .leading, spacing: 8) {
            RoundedRectangle(cornerRadius: CGFloat(style.radius))
              .aspectRatio(PosterLayout.aspect, contentMode: .fit)
            Capsule().frame(height: 11).padding(.trailing, 22)
            Capsule().frame(width: 48, height: 9)
          }.foregroundStyle(.primary.opacity(0.085))
        }
      }.padding().modifier(LoadingPulse(enabled: style.motion))
    }.accessibilityElement(children: .ignore).accessibilityLabel("正在加载媒体库")
  }

  private func browser(_ wall: MovieSets.Wall) -> some View {
    VStack {
      if embedded && !phoneSearch {
        HStack {
          Text(sectionName).font(.headline)
          if let sectionCount, query.filter.isEmpty && query.rules.values.isEmpty {
            Text(sectionCount).font(.subheadline).foregroundStyle(.secondary)
          }
          Spacer()
          controls
        }.padding(.horizontal).buttonStyle(.borderless).frame(minHeight: 38).tint(.primary)
      }
      if previewFailed {
        Button("暂时显示上次内容，点击重试") { retry += 1 }.buttonStyle(.borderless)
      }
      if !loading && !failed && pages.literalSearch {
        Text("当前仅按原文匹配。可缩小搜索范围，或稍后再试拼音搜索。")
          .font(.caption).foregroundStyle(.secondary)
      }
      if loading || failed, query.allLibraries, !query.search.isEmpty,
        query.filter.isEmpty, query.group.isEmpty, let mirror = LibraryMirror.shared
      {
        MirrorResults(
          client: client, mirror: mirror, term: query.search,
          reconnect: failed ? { retryLibrary() } : nil)
      } else if loading {
        catalogPlaceholder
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
        if embedded {
          results(wall)
          moreResults
        } else {
          ScrollView {
            results(wall)
            moreResults
          }.scrollDismissesKeyboard(.immediately)
            #if os(macOS)
              .scrollPosition($position)
              .onScrollPhaseChange { _, phase, context in
                guard phase == .idle, query.search.isEmpty else { return }
                locations?.save(
                  query, y: context.geometry.contentOffset.y + context.geometry.contentInsets.top,
                  batches: pages.batchCount)
              }
              .onChange(of: pages.batchCount, initial: true) {
                guard !restored, let saved = locations?.read(query),
                  pages.batchCount >= saved.batches
                else { return }
                position.scrollTo(y: saved.y)
                restored = true
              }
            #endif
        }
      }
    }
    .toolbar {
      if !embedded && !phoneSearch {
        ToolbarItem(placement: .primaryAction) { HStack { controls }.tint(.primary) }
      }
    }
  }

  @ViewBuilder private var moreResults: some View {
    if !pages.next.isEmpty {
      if moreFailed {
        Button("加载失败，重试") { retryLibrary() }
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

  private func fetch(_ request: Mymedia_V1_CatalogRequest) async throws
    -> Mymedia_V1_CatalogResponse
  {
    let page = try await StatusClient.client(client.address).catalog(request: request).result.get()
    try Task.checkCancellation()
    return page
  }

  private func reload() async throws {
    // Keep the old wall in place until all previously visible batches are ready.
    let count = pages.batchCount
    var updated = pages
    let first = try await fetch(pages.request(query))
    if pages.number == 1 {
      CatalogPreviewStore.shared.save(first, endpoint: client.address, query: query)
    }
    updated.receive(first)
    var target = count
    #if os(macOS)
      if !restored, let saved = locations?.read(query) { target = max(target, saved.batches) }
    #endif
    while updated.batchCount < target && !updated.next.isEmpty {
      let cursor = updated.next
      let page = try await fetch(query.request(after: cursor))
      updated.append(page, after: cursor)
    }
    if pages.batchCount == count {
      pages = updated
      #if os(macOS)
        if !restored, let saved = locations?.read(query),
          updated.batchCount >= saved.batches || updated.next.isEmpty
        {
          position.scrollTo(y: saved.y)
          restored = true
        }
      #endif
    }
  }

  @ViewBuilder private var profileResults: some View {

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
  }
  @ViewBuilder private func results(_ wall: MovieSets.Wall) -> some View {
    profileResults
    if wall.count == 0, let sets {
      NavigationLink("查看全部合集") {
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
          MovieSetCard(group: group, client: client, grid: true)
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
          if phoneSearch
            && !["music", "novel", "comic"].contains(
              clip.libraryKind.isEmpty ? kind : clip.libraryKind)
          {
            searchPoster(clip)
          } else {
            card(clip)
          }
        }.buttonStyle(.plain)
      }
    }.padding(.horizontal, compact ? 16 : Cinema.inset).padding(
      .vertical, embedded ? 0 : 6)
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

}
