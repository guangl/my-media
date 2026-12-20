import SwiftUI

// Refreshing an existing page must not change its layout or expose the offline list.
enum HomeSource {
  case initial, online, offline

  func showsCache(hasLocal: Bool) -> Bool {
    self == .offline && hasLocal
  }
}

public struct ShelfHome: View {
  @Environment(\.cinemaStyle) private var style
  private let store: ShelfStore
  @State private var rows: [HomeRow]
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var libraryCounts: LibraryCounts?
  @State private var libraryPanel: LibraryPanel?
  @State private var clips: [String: Clip] = [:]
  @Environment(\.themeStore) private var theme
  @State private var styling = false
  @State private var settings = false
  @State private var featuredID = ""
  @State private var dismissedID: String?
  @AppStorage private var savedRows: Data?
  @State private var playlists = false
  @State private var refresh = 0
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
        .toolbar {
          ToolbarItem(placement: .primaryAction) {
            Button("编辑首页", systemImage: "slider.horizontal.3") { settings = true }
              .labelStyle(.iconOnly).help("编辑首页")
          }
        }
        #if os(iOS)
          .navigationBarTitleDisplayMode(.inline)
          .toolbarBackground(.hidden, for: .navigationBar)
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
        .sheet(
          isPresented: $settings, onDismiss: { refresh += 1 },
          content: { HomeLayout(rows: $rows) }
        )
        .sheet(
          isPresented: $playlists, onDismiss: { refresh += 1 },
          content: { PlaylistLibrary(store: store) }
        )
        .onChange(of: rows) {
          savedRows = try? JSONEncoder().encode(rows)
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
            do {
              try await Task.sleep(for: .seconds(source == .offline && !store.conflict ? 10 : 120))
            } catch { return }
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
    if source == .initial { return true }
    return !clips.isEmpty && source == .online
      && store.message.isEmpty && !store.conflict && theme?.remote == nil
      && hasContent(HomeRow(.featured))
  }

  private var showsLibrary: Bool {
    !libraries.isEmpty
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
          if !store.message.isEmpty || source == .offline {
            HStack {
              Text(store.message.isEmpty ? "未能加载媒体库。" : store.message).foregroundStyle(.secondary)
              if !store.conflict {
                Button("重试") { refresh += 1 }.disabled(loading)
              }
            }.padding(.horizontal, Cinema.inset)
          }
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
          ForEach(HomeRow.displayed(rows)) { row in
            if hasContent(row) {
              section(row)
            }
          }
          if !source.showsCache(hasLocal: !local.isEmpty)
            && !HomeRow.displayed(rows).contains(where: { hasContent($0) })
          {
            if source == .online {
              ContentUnavailableView(
                "暂无首页内容", systemImage: "film.stack", description: Text("请检查媒体库和首页显示设置。")
              )
              .frame(maxWidth: .infinity).containerRelativeFrame(.vertical) { height, _ in
                height * 0.8
              }
            } else {
              ContentUnavailableView(
                "首页加载失败", systemImage: "arrow.triangle.2.circlepath",
                description: Text("请检查服务器连接，稍后将自动重试。")
              )
              .frame(maxWidth: .infinity).containerRelativeFrame(.vertical) { height, _ in
                height * 0.8
              }
            }
          }
        }
      }.padding(.bottom, 36)
    }.background { Wallpaper() }
  }

  private func section(_ row: HomeRow) -> some View {
    VStack(alignment: .leading, spacing: 14) {
      if row.id != .featured {
        HStack {
          Text(row.title.isEmpty ? HomeRow(row.id).title : row.title).font(.title2.bold())
          Spacer()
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
          if !row.items(store.data).isEmpty {
            NavigationLink {
              ExpandedShelf(row: row, store: store, clips: clips)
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

    .padding(.horizontal, row.id == .featured ? 0 : Cinema.inset)
  }
}

extension ShelfHome {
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
    case .libraryCards: return showsLibrary
    case .pinned: return !store.data.playlists.isEmpty
    case .favorites: return !store.data.visibleFavorites.isEmpty
    case .smart:
      return libraries.contains {
        !LibraryLists.read(LibraryLists.key(client.address, $0.id)).saved.isEmpty
      }
    default: return !visibleItems(row).isEmpty
    }
  }

  @ViewBuilder private func content(_ row: HomeRow) -> some View {
    switch row.id {
    case .libraryCards:
      LibraryTiles(client: client, libraries: libraries, counts: libraryCounts)
    case .pinned:
      #if os(macOS)
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 260), spacing: 16)], spacing: 16) {
          playlistLinks(row, featured: true)
        }
      #else
        playlistLinks(row, featured: false)
      #endif
    case .favorites:
      #if os(macOS)
        ScrollView(.horizontal, showsIndicators: false) {
          LazyHStack(alignment: .top, spacing: CGFloat(style.spacing)) {
            favorites(row)
          }.padding(.vertical, 5)
        }
      #else
        favorites(row)
      #endif
    case .smart:
      ForEach(libraries, id: \.id) { lib in
        let lists = LibraryLists.read(LibraryLists.key(client.address, lib.id))
        ForEach(lists.saved.keys.sorted().prefix(row.limit), id: \.self) { name in
          if let rules = lists.saved[name] {
            NavigationLink(lib.name + " · " + name) {
              CatalogBrowser(
                client: client, kind: lib.kind,
                query: CatalogQuery.desktopLibrary(lib.id, kind: lib.kind, rules: rules),
                smartList: true)
            }
          }
        }
      }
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

  private func playlistLinks(_ row: HomeRow, featured: Bool) -> some View {
    ForEach(store.data.playlists.prefix(row.limit), id: \.id) { list in
      NavigationLink {
        PlaylistView(store: store, id: list.id)
      } label: {
        PlaylistRow(store: store, list: list, featured: featured)
      }.buttonStyle(.plain)
    }
  }

  private func favorites(_ row: HomeRow) -> some View {
    ForEach(store.data.visibleFavorites.prefix(row.limit), id: \.self) { favorite in
      NavigationLink {
        if favorite.kind == "work", let item = clips[favorite.itemID] {
          ClipDetail(client: client, library: item.libraryID, clip: item)
        } else if favorite.kind != "work" {
          CreditProfile(store: store, person: favorite)
        } else {
          Text("作品不可用")
        }
      } label: {
        #if os(macOS)
          Group {
            if favorite.kind == "work", let item = clips[favorite.itemID] {
              HomeTile(item: item, client: client, resume: false, libraryWork: true, saved: true)
            } else {
              VStack(alignment: .leading, spacing: 7) {
                RoundedRectangle(cornerRadius: CGFloat(style.radius)).fill(.primary.opacity(0.07))
                  .aspectRatio(PosterLayout.aspect, contentMode: .fit)
                  .overlay {
                    Image(systemName: favorite.kind == "work" ? "film" : "person.crop.circle")
                      .font(.largeTitle).foregroundStyle(.secondary)
                  }
                Text(favorite.displayName).font(.subheadline.weight(.semibold)).lineLimit(1)
              }
            }
          }.frame(width: CGFloat(style.posterWidth ?? 162))
        #else
          Label(favorite.displayName, systemImage: favorite.kind == "work" ? "film" : "person")
        #endif
      }
      #if os(macOS)
        .buttonStyle(.plain)
      #endif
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
    let enabled = HomeRow.displayed(rows)
    var ids = Set(enabled.flatMap { $0.items(store.data) })
    if let favorites = enabled.first(where: { $0.id == .favorites }) {
      ids.formUnion(
        store.data.visibleFavorites.prefix(favorites.limit).filter { $0.kind == "work" }.map(
          \.itemID))
    }
    async let counts = try? LibraryCounts.load(client.address)
    let page = await store.available(Array(ids))
    guard !Task.isCancelled else { return }
    if let response {
      let summary = await counts
      guard !Task.isCancelled else { return }
      libraryCounts = summary ?? libraryCounts
      libraries = libraryCounts?.visible(response.libraries) ?? response.libraries
    }
    clips = Dictionary(uniqueKeysWithValues: page.map { ($0.id, $0) })
    displayedData = nil
    source = response == nil || (store.syncFailed && !store.conflict) ? .offline : .online
  }
}
