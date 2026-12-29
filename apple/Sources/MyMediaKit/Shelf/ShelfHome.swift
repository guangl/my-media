import MyMediaAPI
import MyMediaUI
import SwiftUI

public struct ShelfHome: View {
  @Environment(\.cinemaStyle) private var style
  private let store: ShelfStore
  @State private var rows: [HomeRow]
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var libraryCounts: LibraryCounts?
  @State private var clips: [String: Clip] = [:]
  @Environment(\.themeStore) private var theme
  @State private var styling = false
  @State private var settings = false
  @State private var showsEditor = true

  @State private var dismissedID: String?
  @AppStorage private var savedRows: Data?
  @State private var playlists = false
  @State private var refresh = 0
  @Environment(\.scenePhase) private var phase
  @State private var loading = false
  #if os(macOS)
    @State private var initialLayout = true
  #endif
  @State private var displayedData: ShelfData?
  @AppStorage("mirrorLimitMiB") private var capacity = 512
  @State private var local: [Clip] = []
  @State private var source: HomeSource
  private var client: PlaybackClient { store.client }

  public init(address: String) {
    let store = ShelfStore.shared(PlaybackClient(address: address))
    let preview = store.preview.flatMap { $0.valid() ? $0 : nil }
    self.init(
      store: store, libraries: preview?.libraries ?? [], clips: preview?.clips ?? store.homeCards)
    _libraryCounts = State(initialValue: preview?.counts)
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
          if showsEditor && phase.monitorsViewing {
            ToolbarItem(placement: .primaryAction) {
              Button("编辑首页", systemImage: "slider.horizontal.3") { settings = true }
                .labelStyle(.iconOnly).help("编辑首页")
            }
          }
        }
        #if os(iOS)
          .modifier(ShelfPlaybackHost(client: client))
          .navigationBarTitleDisplayMode(.inline)
          .toolbarBackground(.hidden, for: .navigationBar)
          .ignoresSafeArea(.container, edges: leadingBanner ? .top : [])
        #endif
        .safeAreaInset(edge: .bottom) {
          if let dismissedID {
            HStack {
              Text("已移出继续观看")
              Button("撤销") { self.dismissedID = nil }
            }.mediaNotice()
              .task(id: dismissedID) {
                do { try await Task.sleep(for: .seconds(5)) } catch { return }
                commitDismissal()
              }
          }
        }
        .onDisappear { commitDismissal() }
        #if os(macOS)
          .onChange(of: phase.monitorsViewing) {
            if !phase.monitorsViewing { commitDismissal() }
          }
          .onChange(of: store.clearedCards) {
            clips = [:]
            local = []
            displayedData = nil
            source = .initial
            refresh += 1
          }
        #endif
        .mediaSheet(isPresented: $styling) { if let theme { ThemeEditor(store: theme) } }
        .mediaSheet(
          isPresented: $settings, onDismiss: { refresh += 1 },
          content: { HomeLayout(rows: $rows) }
        )
        .mediaSheet(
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
        #if os(macOS)
          .task {
            // Let the banner and first rail lay out before SwiftUI prefetches later grids.
            if source == .online {
              do { try await Task.sleep(for: .milliseconds(16)) } catch { return }
            }
            initialLayout = false
          }
        #endif
        .task(id: [
          String(refresh), String(phase.monitorsViewing),
          String(ViewingChanges.shared.revision(client.address)),
        ]) {
          while phase.monitorsViewing && !Task.isCancelled {
            await reload()
            do {
              try await Task.sleep(for: .seconds(source == .offline && !store.conflict ? 10 : 120))
            } catch { return }
          }
        }
        .task(id: phase.monitorsViewing) {
          guard phase.monitorsViewing else { return }
          if source == .online {
            // Let the first frame commit before opening the local database.
            do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
          }
          guard let mirror = LibraryMirror.shared else { return }
          if source == .initial, let cached = await store.mirroredHome(rows: rows, mirror: mirror),
            source == .initial, !Task.isCancelled
          {
            displayedData = store.data
            clips = cached
            source = .online
          }
          while !Task.isCancelled {
            local = Array(
              ((try? await mirror.page(client.address, query: "", offset: 0)) ?? []).prefix(12))
            if !UserDefaults.standard.bool(forKey: "MyMedia.pauseMirror." + client.address) {
              try? await mirror.sync(client.address, limit: capacity << 20)
              #if os(iOS)
                await mirror.updateSpotlight(
                  client.address,
                  enabled: UserDefaults.standard.object(forKey: "indexSpotlight") as? Bool ?? true)
              #endif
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
              MediaHeading("本机缓存")
              ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 16) {
                  ForEach(local, id: \.id) { clip in
                    CachedEntry(client: client, clip: clip).posterCard
                  }
                }
              }
            }.padding(.horizontal, Cinema.inset)
          }
          if theme?.remote != nil {
            MediaNotice("外观同步冲突", .warning) {
              Button("选择保留的版本") { styling = true }
            }.padding(.horizontal, Cinema.inset)
          }
          if !store.message.isEmpty || source == .offline {
            ShelfSyncNotice(store: store, retry: { refresh += 1 })
              .disabled(loading).padding(.horizontal, Cinema.inset)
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
            }.buttonStyle(MediaButtonStyle(.inline))
          }
          // Give the lazy stack one child per visible section, so it can defer
          // building offscreen card grids during navigation.
          let visible = HomeRow.displayed(rows).filter { hasContent($0) }
          #if os(macOS)
            let limit = initialLayout && visible.first?.id == .featured ? 2 : visible.count
            ForEach(visible.prefix(limit)) { row in section(row) }
          #else
            ForEach(visible) { row in section(row) }
          #endif
          if !source.showsCache(hasLocal: !local.isEmpty) && visible.isEmpty {
            if source == .online {
              MediaEmptyState(
                "暂无首页内容", systemImage: "film.stack", description: Text("请检查媒体库和首页显示设置。")
              )
              .frame(maxWidth: .infinity).containerRelativeFrame(.vertical) { height, _ in
                height * 0.8
              }
            } else {
              MediaEmptyState(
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
      #if os(iOS)
        .onScrollGeometryChange(for: Bool.self) { geometry in
          Self.showsEditButton(
            offset: geometry.contentOffset.y, topInset: geometry.contentInsets.top)
        } action: { _, visible in
          showsEditor = visible
        }
      #endif
  }
}

extension ShelfHome {
  private func section(_ row: HomeRow) -> some View {
    VStack(alignment: .leading, spacing: 14) {
      if row.id != .featured {
        HStack {
          MediaHeading(row.title.isEmpty ? HomeRow(row.id).title : row.title)
          Spacer()
          if row.id == .pinned {
            Button("查看全部") { playlists = true }.buttonStyle(MediaButtonStyle(.inline))
          }
          if !row.items(store.data).isEmpty {
            NavigationLink {
              ExpandedShelf(row: row, store: store, clips: clips)
            } label: {
              HStack(spacing: 4) {
                Text("查看全部")
                Image(systemName: "chevron.right")
              }.font(.subheadline.weight(.medium)).foregroundStyle(.tint)
            }.buttonStyle(MediaCardButtonStyle())
          }
        }
      }
      content(row)
    }
    .padding(.horizontal, row.id == .featured ? 0 : Cinema.inset)
  }

  private func visibleItems(_ row: HomeRow) -> [Clip] {
    row.visible(displayedData ?? store.data, clips: clips).filter {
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
          ShelfPlaylistLinks(store: store, row: row, featured: true)
        }
      #else
        ShelfPlaylistLinks(store: store, row: row, featured: false)
      #endif
    case .favorites:
      #if os(macOS)
        ScrollView(.horizontal, showsIndicators: false) {
          LazyHStack(alignment: .top, spacing: CGFloat(style.spacing)) {
            ShelfFavoriteLinks(store: store, row: row, clips: clips)
          }.padding(.vertical, 5)
        }
      #else
        ShelfFavoriteLinks(store: store, row: row, clips: clips)
      #endif
    default:
      let items = visibleItems(row)
      if !items.isEmpty {
        HomeCards(
          row: row, store: store, items: items, leadingBanner: row.id == .featured && leadingBanner,
          onDismiss: { clip in
            commitDismissal()
            dismissedID = clip.id
          })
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
    await loadHome()
  }

  private func loadHome() async {
    let revision = ViewingChanges.shared.revision(client.address)
    let initial = refresh == 0
    async let listing = try? store.directory.load(reuseRecent: initial)
    await ProgressJournal.shared.flush(client)
    await store.loadHome(force: !initial)
    guard !Task.isCancelled else { return }
    let ids = HomeRow.clipIDs(rows, data: store.data)
    let remote = try? await client.clips(ids)
    guard !Task.isCancelled, revision == ViewingChanges.shared.revision(client.address) else {
      return
    }
    let page = remote ?? store.downloadedClips(ids)
    if !store.syncFailed, let remote {
      store.rememberHome(remote, revision: revision)
    }
    // Show cards without waiting for counts. Empty and offline states still need the directory.
    let ready = !page.isEmpty && !store.syncFailed
    if ready {
      show(page)
      source = .online
      store.preview = HomePreview(libraries: libraries, counts: libraryCounts, clips: clips)
    }
    let response = await listing
    guard !Task.isCancelled, revision == ViewingChanges.shared.revision(client.address) else {
      return
    }
    if !ready && (remote != nil || clips.isEmpty) { show(page) }
    if let response {
      libraryCounts = response.counts ?? libraryCounts
      libraries = libraryCounts?.visible(response.libraries) ?? response.libraries
    }
    source =
      response == nil || remote == nil || (store.syncFailed && !store.conflict) ? .offline : .online
    if source == .online {
      store.preview = HomePreview(libraries: libraries, counts: libraryCounts, clips: clips)
    }
  }

  private func show(_ page: [Clip]) {
    clips = Dictionary(uniqueKeysWithValues: page.map { ($0.id, $0) })
    displayedData = nil
  }
}
