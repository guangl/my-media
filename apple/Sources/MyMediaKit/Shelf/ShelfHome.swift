import MyMediaAPI
import MyMediaUI
import SwiftUI

public struct ShelfHome: View {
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
  @State private var artworkRefresh = 0
  @Environment(\.scenePhase) private var phase
  @State private var loading = false
  #if os(macOS)
    @State private var initialLayout = true
  #endif
  @State private var displayedData: ShelfData?
  @AppStorage("mirrorLimitMiB") private var capacity = 512
  @State private var localPanel: OfflineHome.Panel?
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
    clips: [String: Clip] = [:], dismissedID: String? = nil
  ) {
    self.store = store
    let layoutKey = "MyMedia.home." + store.client.address
    _savedRows = AppStorage(layoutKey)
    let bytes = UserDefaults.standard.data(forKey: layoutKey) ?? Data()
    _rows = State(initialValue: rows ?? HomeRow.restore(bytes))
    _libraries = State(initialValue: libraries)
    _clips = State(initialValue: clips)
    _dismissedID = State(initialValue: dismissedID)
    _source = State(initialValue: clips.isEmpty ? .initial : .online)
  }

  public var body: some View {
    NavigationStack {
      shelves
        .toolbar {
          if source != .offline && showsEditor && phase.monitorsViewing {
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
            displayedData = nil
            source = .initial
            refresh += 1
          }
        #endif
        .mediaSheet(isPresented: $styling) { if let theme { ThemeEditor(store: theme) } }
        .mediaSheet(item: $localPanel) { $0.destination(client: client) }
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
              try await Task.sleep(for: .seconds(source == .online || store.conflict ? 120 : 10))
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
    return !clips.isEmpty && source.showsShelves
      && !hasPendingNotice && theme?.remote == nil
      && hasContent(HomeRow(.featured))
  }

  private var hasPendingNotice: Bool {
    store.conflict || (!store.pending.isEmpty && !store.message.isEmpty)
  }

  private var shelves: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 24) {
        if source == .initial {
          HomePlaceholder(banner: leadingBanner)
        } else {
          if theme?.remote != nil {
            MediaNotice("外观同步冲突", .warning) {
              Button("选择保留的版本") { styling = true }
            }.padding(.horizontal, Cinema.inset)
          }
          if hasPendingNotice {
            PendingShelfChanges(store: store, loading: loading) { refresh += 1 }
          }
          if source.showsShelves {
            onlineRows.environment(\.artworkRefresh, artworkRefresh)
          } else {
            OfflineHome(client: client, loading: loading, panel: $localPanel) { refresh += 1 }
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

  @ViewBuilder private var onlineRows: some View {
    let visible = HomeRow.displayed(rows).filter { hasContent($0) }
    let featured = visible.first?.id == .featured
    if featured { section(HomeRow(.featured)) }
    if source == .partial && !hasPendingNotice {
      HStack {
        Text("部分内容暂未更新").foregroundStyle(.secondary)
        Spacer()
        MediaRetry { refresh += 1 }.disabled(loading)
      }.padding(.horizontal, Cinema.inset)
    }
    // Keep a lazy child per row so navigating home does not build every grid.
    let rest = visible.dropFirst(featured ? 1 : 0)
    #if os(macOS)
      ForEach(rest.prefix(initialLayout && featured ? 1 : rest.count)) { row in section(row) }
    #else
      ForEach(rest) { row in section(row) }
    #endif
    if visible.isEmpty && source == .online {
      MediaEmptyState(
        "暂无首页内容", systemImage: "film.stack", description: Text("请检查媒体库和首页显示设置。")
      ).containerRelativeFrame(.vertical) { height, _ in height * 0.8 }
    }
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
    case .libraryCards: return !libraries.isEmpty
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
      ShelfFavoriteLinks(store: store, row: row, clips: clips)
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
    let request = HomeRefresh(store: store, rows: rows, force: refresh != 0)
    guard let result = await request.load(show: show) else { return }
    if let response = result.directory {
      libraryCounts = response.counts ?? libraryCounts
      libraries = libraryCounts?.visible(response.libraries) ?? response.libraries
    }
    source = result.source
    if source == .online {
      store.preview = HomePreview(libraries: libraries, counts: libraryCounts, clips: clips)
    }
  }

  private func show(_ page: [Clip], source: HomeSource) {
    clips = Dictionary(page.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    displayedData = nil
    self.source = source
    artworkRefresh += 1
  }
}
