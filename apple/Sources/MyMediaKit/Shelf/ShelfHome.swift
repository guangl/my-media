import SwiftUI

// Refreshing an existing page must not change its layout or expose the offline list.
enum HomeSource {
  case initial, online, offline

  func showsCache(hasLocal: Bool) -> Bool {
    self == .offline && hasLocal
  }
}

public struct ShelfHome: View {
  private let store: ShelfStore
  @State private var rows: [HomeRow]
  @State private var libraries: [Mymedia_V1_Library] = []
  #if os(iOS)
    @State private var libraryCounts: LibraryCounts?
    @State private var libraryPanel: LibraryPanel?
  #endif
  @State private var clips: [String: Clip] = [:]
  @Environment(\.themeStore) private var theme
  @State private var styling = false
  @State private var settings = false
  @State private var featuredID = ""
  @State private var dismissedID: String?
  @AppStorage private var savedRows: Data?
  @State private var connection = false
  @State private var playlists = false
  @State private var refresh = 0
  @State private var hasSavedWorks = false
  @Environment(\.scenePhase) private var phase
  @State private var loading = false
  @State private var displayedData: ShelfData?
  @AppStorage("mirrorLimitMiB") private var capacity = 512
  @State private var local: [Clip] = []
  @State private var source: HomeSource
  private var client: PlaybackClient { store.client }

  public init(address: String) {
    self.init(store: ShelfStore.shared(PlaybackClient(address: address)))
  }

  init(
    store: ShelfStore, rows: [HomeRow]? = nil, libraries: [Mymedia_V1_Library] = [],
    clips: [String: Clip] = [:], local: [Clip] = [], dismissedID: String? = nil
  ) {
    self.store = store
    let layoutKey = "MyMedia.home." + store.client.address
    _savedRows = AppStorage(layoutKey)
    let bytes = UserDefaults.standard.data(forKey: layoutKey) ?? Data()
    _rows = State(initialValue: rows ?? HomeRow.restore(bytes))
    _libraries = State(initialValue: libraries)
    _clips = State(initialValue: clips)
    _local = State(initialValue: local)
    _dismissedID = State(initialValue: dismissedID)
    _source = State(initialValue: !local.isEmpty ? .offline : (clips.isEmpty ? .initial : .online))
  }

  public var body: some View {
    NavigationStack {
      shelves
        #if os(macOS)
          .navigationTitle("首页")
          .toolbar {
            ToolbarItem {
              Menu("首页选项", systemImage: "slider.horizontal.3") {
                Button("刷新", systemImage: "arrow.clockwise") { refresh += 1 }
                Button("播放列表", systemImage: "list.bullet.rectangle") { playlists = true }
                Button("外观与主题", systemImage: "paintpalette") { styling = true }
                Button("设置首页", systemImage: "slider.horizontal.3") { settings = true }
                Button("连接与扫描", systemImage: "server.rack") { connection = true }
              }
            }
          }
        #else
          .navigationBarTitleDisplayMode(.inline)
          .toolbarBackground(.hidden, for: .navigationBar)
          .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
              Button("编辑首页", systemImage: "slider.horizontal.3") { settings = true }
            }
          }
          .ignoresSafeArea(.container, edges: leadingBanner ? .top : [])
        #endif
        .safeAreaInset(edge: .bottom) {
          if let dismissedID {
            HStack {
              Text("已移出继续观看，历史记录已保留")
              Button("撤销") { self.dismissedID = nil }
            }.padding().background(.regularMaterial, in: Capsule())
              .task(id: dismissedID) {
                do { try await Task.sleep(for: .seconds(5)) } catch { return }
                commitDismissal()
              }
          }
        }
        .onDisappear { commitDismissal() }
        .sheet(isPresented: $styling) { if let theme { ThemeEditor(store: theme) } }
        .sheet(isPresented: $connection) {
          connectionPanel
        }
        .sheet(
          isPresented: $settings, onDismiss: { refresh += 1 },
          content: { HomeLayout(rows: $rows, playlists: store.data.playlists) }
        )
        .sheet(
          isPresented: $playlists, onDismiss: { refresh += 1 },
          content: { PlaylistLibrary(store: store) }
        )
        .onChange(of: rows) {
          savedRows = try? JSONEncoder().encode(rows)
          if !rows.contains(where: { $0.enabled && $0.id == .featured }) { featuredID = "" }
        }
        .onChange(of: savedRows) {
          let restored = HomeRow.restore(savedRows ?? Data())
          if restored != rows {
            rows = restored
            refresh += 1
          }
        }
        .task(id: [String(refresh), String(phase == .active)]) {
          while phase == .active && !Task.isCancelled {
            await reload()
            do { try await Task.sleep(for: .seconds(120)) } catch { return }
          }
        }
        .task {
          guard let mirror = LibraryMirror.shared else { return }
          while !Task.isCancelled {
            local = Array(
              ((try? await mirror.page(client.address, query: "", offset: 0)) ?? []).prefix(12))
            if !UserDefaults.standard.bool(forKey: "MyMedia.pauseMirror." + client.address) {
              try? await mirror.sync(client.address, limit: capacity << 20)
            }
            do { try await Task.sleep(for: .seconds(60)) } catch { return }
          }
        }
    }
  }

  private var leadingBanner: Bool {
    if source == .initial { return rows.first(where: \.enabled)?.id == .featured }
    return !clips.isEmpty && source == .online
      && store.message.isEmpty && !store.conflict && theme?.remote == nil
      && rows.first(where: { $0.enabled && hasContent($0) })?.id == .featured
  }

  private var showsLibrary: Bool {
    #if os(iOS)
      source == .online && !libraries.isEmpty
    #else
      false
    #endif
  }

  private var shelves: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 24) {
        if source == .initial {
          HomePlaceholder(banner: leadingBanner)
        } else {
          if source.showsCache(hasLocal: !local.isEmpty) {
            VStack(alignment: .leading, spacing: 14) {
              Text("本机缓存").font(.title2.bold())
              ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 16) {
                  ForEach(local, id: \.id) { clip in
                    CachedEntry(client: client, clip: clip).posterCard
                  }
                }
              }
            }.padding(.horizontal, Cinema.inset)
          }
          if theme?.remote != nil { Button("外观同步冲突，选择保留的版本") { styling = true } }
          if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
          if store.conflict {
            Section("待同步操作") {
              if store.pending.first?.action == "save" {
                Button("将本机修改另存为新片单") { Task { await store.resolve(duplicate: true) } }
              }
              Button(
                store.pending.first?.action == "save" ? "放弃该片单的全部本机修改，读取服务器版本" : "放弃这次操作，读取服务器版本",
                role: .destructive
              ) {
                Task { await store.resolve(duplicate: false) }
              }
            }
          }
          ForEach(rows.filter(\.enabled)) { row in
            if hasContent(row) {
              section(row)
            }
          }
          if !source.showsCache(hasLocal: !local.isEmpty)
            && !rows.contains(where: { $0.enabled && hasContent($0) })
          {
            ContentUnavailableView(
              "暂无首页内容", systemImage: "film.stack", description: Text("请检查媒体库和首页显示设置。"))
          }
        }
      }.padding(.bottom, 36)
    }.background { Wallpaper() }
  }

  private func section(_ row: HomeRow) -> some View {
    VStack(alignment: .leading, spacing: 14) {
      if row.id != .featured {
        HStack {
          Text(row.title.isEmpty ? row.id.rawValue : row.title).font(.title2.bold())
          Spacer()
          #if os(iOS)
            if row.id == .libraryCards {
              Menu("媒体库选项", systemImage: "ellipsis.circle") {
                Button("刷新", systemImage: "arrow.clockwise") { refresh += 1 }
                Button("本机下载", systemImage: "arrow.down.circle") {
                  libraryPanel = .downloads(.shared)
                }
              }.labelStyle(.iconOnly).font(.title3).frame(width: 44, height: 44)
                .sheet(item: $libraryPanel) { $0.content(client) }
            } else if row.id == .pinned {
              Button("查看全部") { playlists = true }.font(.subheadline).foregroundStyle(.secondary)
            }
          #endif
          if !row.items(store.data).isEmpty {
            NavigationLink {
              if row.id == .recent && source == .online {
                WorkBrowser(client: client)
              } else {
                ExpandedShelf(row: row, store: store, clips: clips)
              }
            } label: {
              HStack(spacing: 4) {
                Text("查看全部")
                Image(systemName: "chevron.right")
              }.font(.subheadline).foregroundStyle(.secondary)
            }.buttonStyle(.plain)
          }
        }
      }
      content(row)
    }
    #if os(macOS)
      .padding(.horizontal, Cinema.inset)
    #else
      .padding(.horizontal, row.id == .featured ? 0 : Cinema.inset)
    #endif
  }
}

private struct HomePlaceholder: View {
  let banner: Bool
  @Environment(\.cinemaStyle) private var style

  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      if banner {
        VStack(alignment: .leading, spacing: 14) {
          Text("本周精选 · 影片标题").font(.largeTitle.bold())
          Text("影片年份和类型").font(.subheadline)
          RoundedRectangle(cornerRadius: 14).fill(.primary.opacity(0.08)).frame(height: 48)
        }
        .padding(.horizontal, Cinema.inset).padding(.bottom, 30)
        .frame(maxWidth: .infinity, alignment: .leading)
        .homeBannerFrame()
        .background(
          LinearGradient(
            colors: [.primary.opacity(0.12), .clear],
            startPoint: .top, endPoint: .bottom))
      }
      VStack(alignment: .leading, spacing: 14) {
        Text("最近入库").font(.title2.bold())
        ScrollView(.horizontal, showsIndicators: false) {
          LazyHStack(spacing: CGFloat(style.spacing)) {
            ForEach(0..<10, id: \.self) { _ in
              VStack(alignment: .leading, spacing: 7) {
                RoundedRectangle(cornerRadius: CGFloat(style.radius))
                  .fill(.primary.opacity(0.08)).aspectRatio(PosterLayout.aspect, contentMode: .fit)
                Text("影片名称").font(.subheadline)
                Text("更新集数").font(.footnote)
              }.frame(width: CGFloat(style.posterWidth ?? 110), alignment: .leading)
            }
          }
        }
      }.padding(.horizontal, Cinema.inset)
    }
    .redacted(reason: .placeholder).allowsHitTesting(false)
    .accessibilityElement(children: .ignore).accessibilityLabel("正在加载首页")
  }
}

extension ShelfHome {
  @ViewBuilder var connectionPanel: some View {
    NavigationStack {
      ConnectionView().navigationTitle("连接与扫描").toolbar {
        Button("完成") { connection = false }
      }
    }
    .frame(minWidth: 300, minHeight: 420)
  }

  private func visibleItems(_ row: HomeRow) -> [Clip] {
    row.visible(displayedData ?? store.data, clips: clips, excluding: featuredID).filter {
      row.id != .continuing || $0.id != dismissedID
    }
  }

  private func commitDismissal() {
    guard let id = dismissedID else { return }
    dismissedID = nil
    Task { await store.change("dismiss", item: id) }
  }

  private func hasContent(_ row: HomeRow) -> Bool {
    switch row.id {
    #if os(iOS)
      case .libraryCards: return showsLibrary
      case .pinned: return !store.data.playlists.isEmpty
    #else
      case .pinned: return store.data.playlists.contains(where: { $0.pinned })
    #endif
    case .favorites: return hasSavedWorks || !store.data.visibleFavorites.isEmpty
    case .smart:
      return libraries.contains {
        !LibraryLists.read(LibraryLists.key(client.address, $0.id)).saved.isEmpty
      }
    default: return !visibleItems(row).isEmpty
    }
  }

  @ViewBuilder private func content(_ row: HomeRow) -> some View {
    switch row.id {
    #if os(iOS)
      case .libraryCards:
        typeTiles
      case .pinned:
        ForEach(store.data.playlists.prefix(row.limit), id: \.id) { list in
          NavigationLink {
            PlaylistView(store: store, id: list.id)
          } label: {
            PlaylistRow(store: store, list: list)
          }.buttonStyle(.plain)
        }
    #else
      case .pinned:
        ForEach(store.data.playlists.filter(\.pinned).prefix(row.limit), id: \.id) { list in
          NavigationLink(list.title) { PlaylistView(store: store, id: list.id) }
        }
    #endif
    case .recent where source == .online:
      WorkWall(
        client: client, query: WorkQuery(), offset: .constant(0), limit: row.limit, grid: row.grid
      )
      .id(refresh)
    case .favorites:
      favorites(row)
    case .smart:
      smartLists(row)
    default:
      let items = visibleItems(row)
      if !items.isEmpty {
        HomeCards(
          row: row, store: store, items: items, leadingBanner: row.id == .featured && leadingBanner,
          featuredID: $featuredID,
          onDismiss: { clip in
            commitDismissal()
            dismissedID = clip.id
          })
      }
    }
  }

  private func smartLists(_ row: HomeRow) -> some View {
    ForEach(libraries, id: \.id) { lib in
      let lists = LibraryLists.read(LibraryLists.key(client.address, lib.id))
      ForEach(lists.saved.keys.sorted().prefix(row.limit), id: \.self) { name in
        if let rules = lists.saved[name] {
          NavigationLink(lib.name + " · " + name) {
            CatalogBrowser(
              client: client, kind: lib.kind,
              query: CatalogQuery(library: lib.id, search: "", filter: rules.state, rules: rules),
              smartList: true)
          }
        }
      }
    }
  }

  #if os(iOS)
    private var typeTiles: some View {
      HStack {
        ForEach(WorkGroup.kinds, id: \.self) { kind in
          NavigationLink {
            WorkBrowser(client: client, kind: kind)
          } label: {
            Text(WorkGroup.labels[kind] ?? kind).frame(maxWidth: .infinity, minHeight: 44)
              .background(.thinMaterial, in: .rect(cornerRadius: 12))
          }.buttonStyle(.plain)
        }
      }
    }
  #endif

  @ViewBuilder private func favorites(_ row: HomeRow) -> some View {
    if source == .online && hasSavedWorks {
      WorkWall(
        client: client, query: WorkQuery(favorites: true), offset: .constant(0),
        limit: row.limit, grid: row.grid
      ).id(store.data.favorites)
    }
    ForEach(
      store.data.visibleFavorites.filter { !hasSavedWorks || $0.kind != "work" }.prefix(
        row.limit), id: \.self
    ) { favorite in
      NavigationLink {
        if favorite.kind == "work", let item = clips[favorite.itemID] {
          ClipDetail(client: client, library: item.libraryID, clip: item)
        } else if !favorite.tmdbPersonID.isEmpty {
          PersonDetails(store: store, id: favorite.tmdbPersonID, name: favorite.name)
        } else if favorite.kind != "work" {
          CreditProfile(store: store, person: favorite)
        } else {
          Text("作品不可用")
        }
      } label: {
        Label(favorite.displayName, systemImage: favorite.kind == "work" ? "film" : "person")
      }
      .contextMenu {
        Button("取消收藏") { Task { await store.change("unfavorite", favorite: favorite) } }
      }
    }
  }

  private func reload() async {
    // A new SwiftUI task can arrive before the cancelled request has unwound.
    while loading {
      do { try await Task.sleep(for: .milliseconds(50)) } catch { return }
    }
    guard !Task.isCancelled else { return }
    loading = true
    // Keep the previous IDs paired with their posters until the new clips arrive.
    if displayedData == nil { displayedData = store.data }
    defer { loading = false }
    await store.sync(home: true)
    if Task.isCancelled { return }
    let response = try? await StatusClient.client(client.address).listLibraries(request: .init())
      .result.get()
    guard !Task.isCancelled else { return }
    let enabled = rows.filter(\.enabled)
    var ids = Set(enabled.flatMap { $0.items(store.data) })
    if let favorites = enabled.first(where: { $0.id == .favorites }) {
      ids.formUnion(
        store.data.visibleFavorites.prefix(favorites.limit).filter { $0.kind == "work" }.map(
          \.itemID))
    }
    #if os(iOS)
      async let counts = try? LibraryCounts.load(client.address)
    #endif
    if response != nil && enabled.contains(where: { $0.id == .favorites }) {
      let favorites = try? await client.works(WorkQuery(favorites: true))
      guard !Task.isCancelled else { return }
      hasSavedWorks = favorites?.groups.isEmpty == false
    } else {
      hasSavedWorks = false
    }
    let page = await store.available(Array(ids))
    guard !Task.isCancelled else { return }
    if let response {
      #if os(iOS)
        let summary = await counts
        guard !Task.isCancelled else { return }
        libraryCounts = summary ?? libraryCounts
        libraries = libraryCounts?.visible(response.libraries) ?? response.libraries
      #else
        libraries = response.libraries
      #endif
    }
    clips = Dictionary(uniqueKeysWithValues: page.map { ($0.id, $0) })
    displayedData = nil
    source = response == nil ? .offline : .online
  }
}

struct ExpandedShelf: View {
  let row: HomeRow
  let store: ShelfStore
  @State var clips: [String: Clip]
  @State private var loading = true

  var body: some View {
    ShelfPosterGrid(
      row: row, store: store, items: row.visible(store.data, clips: clips, expanded: true),
      loading: loading
    )
    .task {
      let missing = row.items(store.data, expanded: true).filter { clips[$0] == nil }
      for clip in await store.available(missing) { clips[clip.id] = clip }
      loading = false
    }
  }
}

struct ShelfPosterGrid: View {
  let row: HomeRow
  let store: ShelfStore
  let items: [Clip]
  let loading: Bool
  var library: String?
  var summaries: [String: WorkSummary] = [:]
  var groups: [MovieSet] = []
  var retry: (() -> Void)?

  @State private var byTitle = false
  @State private var index = PosterIndex([])
  @State private var position = ScrollPosition(idType: String.self)

  private var showsIndex: Bool {
    row.id != .continuing && index.keys.count > 1
  }

  private func jump(to key: String) {
    guard let id = index.first[key] else { return }
    byTitle = true
    position.scrollTo(id: id, anchor: .top)
  }

  private var grid: HomeRow {
    var value = row
    value.grid = true
    return value
  }

  var body: some View {
    let clips = Dictionary(items.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    let ordered = byTitle ? index.ids.compactMap { clips[$0] } : items
    ScrollView {
      HomeCards(
        row: grid, store: store, items: ordered, library: library, summaries: summaries,
        groups: groups
      )
      .padding(16).padding(.trailing, showsIndex ? 12 : 0)
      if let retry {
        Button("读取片库失败，重试", action: retry)
      } else if loading {
        ProgressView()
      } else if items.isEmpty && groups.isEmpty {
        ContentUnavailableView("暂无可用内容", systemImage: "film.stack")
      }
    }
    .scrollPosition($position)
    .overlay(alignment: .trailing) {
      if showsIndex {
        PosterIndexRail(keys: index.keys, jump: jump)
      }
    }
    .onChange(of: items.map(\.id), initial: true) {
      if row.id != .continuing && !loading { index = PosterIndex(items) }
    }
    .onChange(of: loading) {
      if !loading && row.id != .continuing { index = PosterIndex(items) }
    }
    .navigationTitle(row.title.isEmpty ? row.id.rawValue : row.title)
    .toolbar {
      if row.id != .continuing && library == nil {
        Menu {
          Picker(
            "排序",
            selection: Binding(
              get: { byTitle },
              set: {
                byTitle = $0
                position.scrollTo(edge: .top)
              })
          ) {
            Text(row.id == .recent ? "最近入库" : "默认顺序").tag(false)
            Text("按名称").tag(true)
          }
        } label: {
          Label("排序", systemImage: "ellipsis")
        }
      }
    }
  }
}

struct PosterIndex {
  let ids: [String]
  let keys: [String]
  let first: [String: String]

  init(_ clips: [Clip]) {
    let entries = clips.map { clip in
      let title = clip.title.isEmpty ? clip.series : clip.title
      let latin = title.applyingTransform(.toLatin, reverse: false) ?? title
      let name = latin.folding(options: [.diacriticInsensitive, .widthInsensitive], locale: nil)
        .uppercased().drop(while: { !$0.isLetter && !$0.isNumber })
      let key = name.first.flatMap { $0.isASCII && $0.isLetter ? String($0) : nil } ?? "#"
      return (id: clip.id, key: key, name: String(name))
    }.sorted { left, right in
      if left.key != right.key { return left.key < right.key }
      return left.name.localizedStandardCompare(right.name) == .orderedAscending
    }
    ids = entries.map(\.id)
    var starts: [String: String] = [:]
    for entry in entries where starts[entry.key] == nil { starts[entry.key] = entry.id }
    first = starts
    keys = starts.keys.sorted()
  }

  static func previewOffset(index: Int, count: Int, height: CGFloat, available: CGFloat) -> CGFloat
  {
    guard count > 0 else { return 0 }
    let center = (CGFloat(index) + 0.5) * height / CGFloat(count) - height / 2
    let limit = max(0, (available - 124) / 2)
    return min(limit, max(-limit, center))
  }

  static func offset(y: CGFloat, height: CGFloat, count: Int) -> Int? {
    guard count > 0, height > 0 else { return nil }
    return min(count - 1, max(0, Int(y / height * CGFloat(count))))
  }
}

private struct PosterIndexRail: View {
  let keys: [String]
  let jump: (String) -> Void
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @GestureState private var pressing = false
  @State private var selection: Int?

  var body: some View {
    GeometryReader { proxy in
      let height = min(proxy.size.height, CGFloat(keys.count) * 15)
      VStack(spacing: 0) {
        ForEach(keys, id: \.self) { key in
          Text(key).font(.system(size: 11, weight: .semibold, design: .rounded))
            .foregroundStyle(
              selection == keys.firstIndex(of: key) ? Color.primary : Color.accentColor
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { jump(key) }
        }
      }
      .frame(height: height)
      .contentShape(Rectangle())
      .gesture(
        DragGesture(minimumDistance: 0)
          .updating($pressing) { _, active, _ in active = true }
          .onChanged { value in
            guard
              let i = PosterIndex.offset(y: value.location.y, height: height, count: keys.count),
              i != selection
            else { return }
            selection = i
            jump(keys[i])
          }.onEnded { _ in selection = nil }
      )
      .onChange(of: pressing) { if !pressing { selection = nil } }
      .sensoryFeedback(.selection, trigger: selection) { _, new in new != nil }
      .overlay(alignment: .trailing) {
        if let selection, keys.indices.contains(selection) {
          loupe(selection)
            .offset(
              x: -62,
              y: PosterIndex.previewOffset(
                index: selection, count: keys.count, height: height, available: proxy.size.height)
            )
            .animation(
              reduceMotion ? nil : .interactiveSpring(duration: 0.13, extraBounce: 0),
              value: selection
            )
            .transition(
              reduceMotion
                ? .opacity : .scale(scale: 0.65, anchor: .trailing).combined(with: .opacity)
            )
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
      }
      .animation(
        reduceMotion ? .easeOut(duration: 0.1) : .snappy(duration: 0.18), value: selection != nil
      )
      .frame(maxHeight: .infinity)
    }.frame(width: 24)
  }

  private func loupe(_ index: Int) -> some View {
    VStack(spacing: 4) {
      neighbor(index - 1)
      Text(keys[index])
        .font(.system(size: 32, weight: .bold, design: .rounded))
        .foregroundStyle(.black)
        .frame(width: 52, height: 52)
        .background(Cinema.accent, in: .circle)
      neighbor(index + 1)
    }
    .frame(width: 66, height: 116)
    .background(.thickMaterial, in: .capsule)
    .overlay { Capsule().stroke(.primary.opacity(0.15), lineWidth: 0.5) }
    .shadow(color: .black.opacity(0.25), radius: 10, y: 3)
    .fixedSize()
  }

  private func neighbor(_ index: Int) -> some View {
    Text(keys.indices.contains(index) ? keys[index] : "")
      .font(.system(size: 15, weight: .semibold, design: .rounded))
      .foregroundStyle(.secondary).frame(height: 19)
  }
}
