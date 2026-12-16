import SwiftUI
import UniformTypeIdentifiers

public struct ShelfHome: View {
  @Environment(\.colorScheme) private var scheme
  private let store: ShelfStore
  private let layoutKey: String
  @State private var rows: [HomeRow]
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var clips: [String: Clip] = [:]
  @Environment(\.themeStore) private var theme
  @State private var styling = false
  @State private var settings = false
  @State private var history = false
  @State private var downloads = false
  @State private var featuredID = ""
  @State private var dismissedID: String?
  @AppStorage private var savedRows: Data?
  @State private var connection = false
  @State private var playlists = false
  @State private var refresh = 0
  @Environment(\.scenePhase) private var phase
  @State private var loading = false
  @AppStorage("mirrorLimitMiB") private var capacity = 512
  @State private var local: [Clip] = []
  @State private var offline = false
  private var client: PlaybackClient { store.client }

  public init(address: String) {
    self.init(store: ShelfStore.shared(PlaybackClient(address: address)))
  }

  init(
    store: ShelfStore, rows: [HomeRow]? = nil, libraries: [Mymedia_V1_Library] = [],
    clips: [String: Clip] = [:], local: [Clip] = []
  ) {
    self.store = store
    layoutKey = "MyMedia.home." + store.client.address
    _savedRows = AppStorage(layoutKey)
    let bytes = UserDefaults.standard.data(forKey: layoutKey) ?? Data()
    _rows = State(initialValue: rows ?? HomeRow.restore(bytes))
    _libraries = State(initialValue: libraries)
    _clips = State(initialValue: clips)
    _local = State(initialValue: local)
    _offline = State(initialValue: !local.isEmpty)
  }

  public var body: some View {
    NavigationStack {
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 24) {
          if loading && clips.isEmpty { ProgressView().frame(maxWidth: .infinity) }
          if (offline || loading) && !local.isEmpty {
            Section("本机缓存") {
              ForEach(local, id: \.id) { clip in CachedEntry(client: client, clip: clip) }
            }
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
              VStack(alignment: .leading, spacing: 14) {
                if row.id != .featured {
                  HStack {
                    Text(row.title.isEmpty ? row.id.rawValue : row.title).font(.title2.bold())
                    Spacer()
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
              #if os(macOS)
                .padding(.horizontal, Cinema.inset)
              #else
                .padding(.horizontal, row.id == .featured ? 0 : Cinema.inset)
              #endif
            }
          }
          #if os(iOS)
            Button("编辑首页栏目", systemImage: "slider.horizontal.3") { settings = true }
              .frame(maxWidth: .infinity).padding()
          #endif
          if !loading && !rows.contains(where: { $0.enabled && hasContent($0) }) {
            ContentUnavailableView(
              "暂无首页内容", systemImage: "film.stack", description: Text("请检查媒体库和首页显示设置。"))
          }
        }.padding(.bottom, 36)
      }.background { Wallpaper() }
        #if os(macOS)
          .navigationTitle("首页")
        #else
          .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar {
          #if os(iOS)
            ToolbarItem(placement: .topBarLeading) {
              Text("MyMedia").font(.title2.bold())
            }
            ToolbarItem(placement: .topBarTrailing) {
              Button("下载", systemImage: "arrow.down.circle") { downloads = true }
            }
            ToolbarItem(placement: .topBarTrailing) {
              Button("观看历史", systemImage: "clock.arrow.circlepath") { history = true }
            }
          #endif
          #if os(macOS)
            ToolbarItem {
              Menu("首页选项", systemImage: "slider.horizontal.3") {
                Button("刷新", systemImage: "arrow.clockwise") { refresh += 1 }
                Button("播放列表", systemImage: "list.bullet.rectangle") { playlists = true }
                Button("外观与主题", systemImage: "paintpalette") { styling = true }
                Button("设置首页", systemImage: "slider.horizontal.3") { settings = true }
                Button("连接与扫描", systemImage: "server.rack") { connection = true }
              }
            }
          #endif
        }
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
        .sheet(isPresented: $downloads) {
          if let store = DownloadStore.shared {
            DownloadsView(client: client, store: store)
          } else {
            Text("无法打开下载目录")
          }
        }
        .sheet(isPresented: $history) { HistoryView(client: client) }
        .sheet(isPresented: $styling) { if let theme { ThemeEditor(store: theme) } }
        .sheet(isPresented: $connection) {
          NavigationStack {
            ConnectionView().navigationTitle("连接与扫描").toolbar {
              Button("完成") { connection = false }
            }
          }
          .frame(minWidth: 300, minHeight: 420)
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
        .refreshable { await reload() }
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

  private func visibleItems(_ row: HomeRow) -> [Clip] {
    row.visible(store.data, clips: clips, excluding: featuredID).filter {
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
    case .pinned: return store.data.playlists.contains(where: { $0.pinned })
    case .favorites: return !store.data.favorites.isEmpty
    case .smart:
      return libraries.contains {
        !LibraryLists.read(LibraryLists.key(client.address, $0.id)).saved.isEmpty
      }
    case .libraries: return !libraries.isEmpty
    default: return !visibleItems(row).isEmpty
    }
  }

  @ViewBuilder private func content(_ row: HomeRow) -> some View {
    switch row.id {
    case .pinned:
      ForEach(store.data.playlists.filter(\.pinned).prefix(row.limit), id: \.id) { list in
        NavigationLink(list.title) { PlaylistView(store: store, id: list.id) }
      }
    case .favorites:
      favorites(row)
    case .smart:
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
    case .libraries:
      ForEach(libraries.prefix(row.limit), id: \.id) { lib in
        NavigationLink(lib.name) {
          CatalogBrowser(
            client: client, kind: lib.kind,
            query: CatalogQuery(library: lib.id, search: "", filter: ""))
        }
      }
    default:
      let items = visibleItems(row)
      if !items.isEmpty {
        HomeCards(
          row: row, store: store, items: items, featuredID: $featuredID,
          onDismiss: { clip in
            commitDismissal()
            dismissedID = clip.id
          })
      }
    }
  }

  private func favorites(_ row: HomeRow) -> some View {
    ForEach(store.data.favorites.prefix(row.limit), id: \.self) { favorite in
      NavigationLink {
        if favorite.kind == "work", let item = clips[favorite.itemID] {
          ClipDetail(client: client, library: item.libraryID, clip: item)
        } else if !favorite.tmdbPersonID.isEmpty {
          PersonDetails(store: store, id: favorite.tmdbPersonID, name: favorite.name)
        } else if !favorite.bangumiCharacterID.isEmpty {
          CharacterDetails(store: store, id: favorite.bangumiCharacterID, name: favorite.name)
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
    defer { loading = false }
    await store.sync(home: true)
    if Task.isCancelled { return }
    if let response = try? await StatusClient.client(client.address).listLibraries(request: .init())
      .result.get()
    {
      libraries = response.libraries
      offline = false
    } else {
      offline = true
    }
    let enabled = rows.filter(\.enabled)
    var ids = Set(enabled.flatMap { $0.items(store.data) })
    if let favorites = enabled.first(where: { $0.id == .favorites }) {
      ids.formUnion(
        store.data.favorites.prefix(favorites.limit).filter { $0.kind == "work" }.map(\.itemID))
    }
    let page = await store.available(Array(ids))
    if !Task.isCancelled { clips = Dictionary(uniqueKeysWithValues: page.map { ($0.id, $0) }) }
  }
}

private struct ExpandedShelf: View {
  let row: HomeRow
  let store: ShelfStore
  @State var clips: [String: Clip]
  @State private var loading = true

  private var grid: HomeRow {
    var value = row
    value.grid = true
    return value
  }

  var body: some View {
    ScrollView {
      let items = row.visible(store.data, clips: clips, expanded: true)
      HomeCards(row: grid, store: store, items: items).padding(Cinema.inset)
      if loading {
        ProgressView()
      } else if items.isEmpty {
        ContentUnavailableView("暂无可用内容", systemImage: "film.stack")
      }
    }
    .navigationTitle(row.title.isEmpty ? row.id.rawValue : row.title)
    .task {
      let missing = row.items(store.data, expanded: true).filter { clips[$0] == nil }
      for clip in await store.available(missing) { clips[clip.id] = clip }
      loading = false
    }
  }
}

struct PlaylistLibrary: View {
  let store: ShelfStore
  @State private var creating = false
  @State private var importing = false
  @State private var error = ""
  @Environment(\.dismiss) private var dismiss

  static func read(_ url: URL) throws -> Playlist {

    let accessed = url.startAccessingSecurityScopedResource()
    defer { if accessed { url.stopAccessingSecurityScopedResource() } }
    guard let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize,
      size <= 1_000_000
    else { throw URLError(.dataLengthExceedsMaximum) }
    return try PlaylistFile.decode(Data(contentsOf: url))
  }

  var body: some View {
    NavigationStack {
      List {
        Button("新建播放列表") { creating = true }
        Button("从当前服务器的 JSON 片单导入") { importing = true }
        if !error.isEmpty { Text(error) }
        if !store.message.isEmpty { Text(store.message) }
        ForEach(store.data.playlists, id: \.id) { list in
          NavigationLink(list.title + " · \(list.items.count) 项") {
            PlaylistView(store: store, id: list.id)
          }
        }
      }.navigationTitle("播放列表")
        .toolbar { Button("完成") { dismiss() } }
        .sheet(isPresented: $creating) { PlaylistEditor(store: store, list: .new()) }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
          do {
            let list = try Self.read(result.get())
            error = ""
            Task { await store.change("save", list: list) }
          } catch { self.error = "无法导入，请检查文件格式及条目 ID。" }
        }
        .task { await store.sync() }
    }.frame(minWidth: 300, minHeight: 380)
  }
}
