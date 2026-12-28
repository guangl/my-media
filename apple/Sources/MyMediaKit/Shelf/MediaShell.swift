import MyMediaAPI
import MyMediaUI
import SwiftUI

#if os(macOS)
  import AppKit
#endif

extension ScenePhase {
  var monitorsViewing: Bool {
    #if os(macOS)
      // A visible window can be inactive while the user controls another device.
      self != .background
    #else
      self == .active
    #endif
  }
}

public struct MediaShell: View {
  @Environment(\.scenePhase) private var phase
  @State private var locations = CatalogLocations()
  let client: PlaybackClient
  private var store: ShelfStore { ShelfStore.shared(client) }
  @State private var route: MediaRoute = .home
  @State private var navigationID = UUID()
  #if os(macOS)
    @State private var stack = MediaStack()
  #endif
  @AppStorage("indexSpotlight") private var indexSpotlight = true
  @State private var narrowWindow = false
  @State private var narrowColumns: NavigationSplitViewVisibility = .detailOnly
  @State private var visibility: NavigationSplitViewVisibility = .all
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var editing = false
  @State private var connection = false
  @State private var styling = false
  @State private var updates = false
  @State private var previousRoute: MediaRoute = .home
  @State private var reviewingProgress = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var theme: ThemeStore
  private var appearance: CinemaAppearance { theme.settings.appearance }
  @Environment(\.colorScheme) private var scheme

  public init(address: String) {
    client = PlaybackClient(address: address)
    _theme = State(initialValue: ThemeStore(address))
  }

  init(address: String, libraries: [Mymedia_V1_Library], route: MediaRoute) {
    self.init(address: address)
    _libraries = State(initialValue: libraries)
    _route = State(initialValue: route)
  }

  public var body: some View {
    Group {
      #if os(macOS)
        NavigationSplitView(
          columnVisibility: narrowWindow ? $narrowColumns : $visibility
        ) {
          sidebar.navigationSplitViewColumnWidth(min: 190, ideal: 218, max: 300)
        } detail: {
          // Preserve the laid-out home between sidebar selections. A hidden home
          // must not poll, rotate banners or receive mouse or accessibility events.
          ZStack {
            ShelfHome(address: client.address)
              .environment(\.scenePhase, route == .home ? phase : .background)
              .opacity(route == .home ? 1 : 0)
              .allowsHitTesting(route == .home)
              .accessibilityHidden(route != .home)
            if route != .home {
              section(route).id(route).transition(.identity)
            }
          }
          .toolbar {
            if !route.hasSearchField {
              ToolbarItem(placement: .primaryAction) {
                Button {
                  selectRoute(.search)
                } label: {
                  HStack {
                    Image(systemName: "magnifyingglass")
                    Text("搜索媒体库")
                    Spacer(minLength: 12)
                    Text("⌘F").font(.caption)
                  }.frame(idealWidth: 190, maxWidth: 230).foregroundStyle(.secondary)
                }.keyboardShortcut("f").help("搜索媒体库")
              }
            }
          }
        }.navigationSplitViewStyle(.balanced).id(navigationID)
          .environment(\.mediaStack, stack)
          .environment(\.catalogLocations, locations)
          .environment(\.colorScheme, appearance.scheme ?? scheme)
          .frame(minWidth: 560, minHeight: 410)
          .onGeometryChange(for: Bool.self) {
            $0.size.width < 760
          } action: { narrow in
            narrowWindow = narrow
          }
          .task(id: route == .home ? libraries.map(\.id) : []) {
            guard route == .home, !libraries.isEmpty else { return }
            do { try await Task.sleep(for: .seconds(1)) } catch { return }
            await CatalogPreviewStore.shared.prepareSidebar(libraries, address: client.address)
          }
          .disabled(styling)
          .accessibilityHidden(styling)
          .overlay {
            if styling {
              SettingsOverlay(client: client) { styling = false }
                .transition(.opacity.combined(with: .scale(scale: 0.985)))
                .environment(\.colorScheme, appearance.scheme ?? scheme)
            }
          }
          .animation(.smooth(duration: 0.24), value: styling)
          .mediaSheet(isPresented: $connection) {
            ConnectionView(compact: true).mediaPanelTheme()
          }
          .mediaSheet(isPresented: $editing) { PlaylistLibrary(store: store) }
          .onChange(of: store.data.playlists.map(\.id)) { old, new in
            if case .playlist(let id) = route, old.contains(id), !new.contains(id) { route = .home }
          }
      #else
        // Measure outside the tab bar so returning from a full-screen detail keeps the same hero height.
        GeometryReader { window in
          TabView(selection: $route) {
            Tab("首页", systemImage: "house", value: MediaRoute.home) { section(.home) }
            Tab("订阅", systemImage: "calendar", value: MediaRoute.subscriptions) {
              section(.subscriptions)
            }
            Tab("我的", systemImage: "person.crop.circle", value: MediaRoute.personal) {
              section(.personal)
            }
            Tab("搜索", systemImage: "magnifyingglass", value: MediaRoute.search) {
              section(.search)
            }
          }
          .environment(
            \.homeWindowHeight,
            window.size.height + window.safeAreaInsets.top + window.safeAreaInsets.bottom
          )
        }.environment(\.catalogLocations, locations)
      #endif
    }
    #if os(macOS)
      .focusedSceneValue(\.mediaNavigation, navigation)
      .mediaSheet(isPresented: $updates) { UpdatePanel(server: client.address).mediaPanelTheme() }
      .background(
        WindowAppearance(selection: appearance)
          .task {
            while !Task.isCancelled {
              let response = try? await store.directory.load(reuseRecent: true)
              guard !Task.isCancelled else { return }
              if let response { libraries = response.visible }
              do { try await Task.sleep(for: .seconds(response == nil ? 10 : 120)) } catch {
                return
              }
            }
          }
      )
    #else
      .preferredColorScheme(appearance.scheme)
      .task(id: indexSpotlight) {
        await LibraryMirror.shared?.updateSpotlight(client.address, enabled: indexSpotlight)
      }
      .fullScreenCover(item: PhoneActions.shared.presentation(playback: true)) { target in
        PhoneDestination(client: client, target: target)
      }
      .mediaSheet(item: PhoneActions.shared.presentation(playback: false)) { target in
        PhoneDestination(client: client, target: target)
      }
    #endif
    .tint(theme.settings.accent ?? Cinema.tint(appearance.scheme ?? scheme))
    .environment(\.themeStore, theme)
    .mediaAppearance(theme.settings)
    .font(theme.settings.bodyFont)
    .transaction {
      if reduceMotion || !theme.settings.motion {
        $0.disablesAnimations = true
        $0.animation = nil
      }
    }
    .safeAreaInset(edge: .top) {
      if let count = ProgressJournal.shared.rejected[client.address]?.count, count > 0 {
        HStack {
          Text("服务器未接受 \(count) 条播放进度，已保留在本机。请检查时间和媒体来源。")
          Button("查看") { reviewingProgress = true }
        }.font(.caption).mediaNotice()
      }
    }
    .mediaSheet(isPresented: $reviewingProgress) { RejectedProgress(client: client) }
    .task {
      while !Task.isCancelled {
        await ViewingClock.shared.refresh(client)
        do { try await Task.sleep(for: .seconds(60)) } catch { return }
      }
    }
    .task(id: phase) {
      guard phase.monitorsViewing else { return }
      while !Task.isCancelled {
        do {
          let changed = try await store.checkViewingChanges { cursor in
            try await client.records("history", after: cursor)
          }
          if changed {
            try? await DownloadStore.shared?.refreshPositions(client.address, fetch: client.clips)
          }
          try await Task.sleep(for: .seconds(3))
        } catch {
          do { try await Task.sleep(for: .seconds(15)) } catch { return }
        }
      }
    }
    .task(id: theme.enabled) {
      while theme.enabled && !Task.isCancelled {
        await theme.sync()
        do { try await Task.sleep(for: .seconds(60)) } catch { return }
      }
    }
    .task {
      DownloadStore.shared?.resumeQueue()
      var nextRefresh = ContinuousClock.now
      while !Task.isCancelled {
        let replaying = !ProgressJournal.shared.pending(client.address).isEmpty
        await ProgressJournal.shared.flush(client)
        await OfflineMarks.shared.flush(client)
        if !store.pending.isEmpty { await store.sync() }
        if ContinuousClock.now >= nextRefresh || replaying {
          try? await DownloadStore.shared?.refreshPositions(client.address, fetch: client.clips)
          nextRefresh = ContinuousClock.now.advanced(by: .seconds(60))
        }
        do { try await Task.sleep(for: .seconds(10)) } catch { return }
      }
    }
  }

}

extension MediaShell {
  @ViewBuilder func section(_ target: MediaRoute) -> some View {
    switch target {
    case .subscriptions: SubscriptionsView(address: client.address)
    case .home: ShelfHome(address: client.address)
    case .library: MediaHome(address: client.address)
    case .search:
      #if os(macOS)
        searchPanel
      #else
        MediaHome(address: client.address, searching: true)
      #endif
    case .smart(let library, let name):
      NavigationStack {
        if let source = libraries.first(where: { $0.id == library }) {
          SavedFilters(address: client.address, library: library) { saved in
            if let rules = saved[name] {
              CatalogBrowser(
                client: client, kind: source.kind,
                query: CatalogQuery.desktopLibrary(library, kind: source.kind, rules: rules),
                smartList: true
              ).id(rules).mediaPage().navigationTitle(name)
            } else {
              MediaEmptyState("智能列表已移除", systemImage: "line.3.horizontal.decrease")
            }
          }
        }
      }
    case .collection(let id):
      MediaHome(address: client.address, selectedID: id, visibleLibraries: libraries)
    case .playlist(let id):
      NavigationStack {
        PlaylistView(store: store, id: id, onDelete: { route = .home }).mediaPage()
      }
    case .personal, .favorites, .downloads, .settings: personalSection(target)
    }
  }

  @ViewBuilder private func personalSection(_ target: MediaRoute) -> some View {
    switch target {
    case .personal: PersonalLibrary(client: client)
    case .favorites: FavoriteLibrary(store: store)
    case .downloads:
      if let downloads = DownloadStore.shared {
        DownloadsView(client: client, store: downloads, embedded: true)
      } else {
        MediaEmptyState("无法打开下载目录", systemImage: "externaldrive.badge.xmark")
      }
    case .settings: ConnectionView().navigationTitle("连接与扫描")
    default: EmptyView()
    }
  }

  #if os(macOS)
    var searchPanel: some View {
      MediaHome(
        address: client.address, initialLibrary: previousRoute.searchLibrary ?? "", searching: true,
        closeSearch: {
          selectRoute(previousRoute)
        })
    }

    private var sidebarInk: Color { (appearance.scheme ?? scheme) == .dark ? .white : .black }

    private var navigation: MacNavigation? {
      guard !styling, !connection, !editing, !updates, !reviewingProgress
      else { return nil }
      return MacNavigation(select: selectRoute, updates: { updates = true })
    }

    private func selectRoute(_ target: MediaRoute) {
      if target == .search && route != .search { previousRoute = route }
      if narrowWindow { narrowColumns = .detailOnly }
      var transaction = Transaction()
      transaction.disablesAnimations = true
      withTransaction(transaction) {
        if route == .home, target == .home, stack.destinations.count == 1,
          let dismiss = stack.homeDetail
        {
          dismiss()
          return
        }
        if stack.requiresReset(from: route, to: target) {
          stack = MediaStack()
          navigationID = UUID()
        }
        route = target
      }
    }

    private func entry(_ target: MediaRoute, _ title: String, _ icon: String) -> some View {
      let selected = route == target
      return Button {
        selectRoute(target)
      } label: {
        MediaNavigationLabel(
          title, icon: icon, selected: selected,
          tint: theme.settings.accent ?? Cinema.tint(appearance.scheme ?? scheme))
      }
      .buttonStyle(MediaCardButtonStyle()).help(title).listRowSeparator(.hidden)
      .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private var sidebar: some View {
      List {
        entry(.home, "首页", "house")
        entry(.subscriptions, "订阅", "calendar")
        if !libraries.isEmpty {
          Section {
            ForEach(libraries, id: \.id) { lib in
              entry(.collection(lib.id), lib.name, lib.kind == "movie" ? "film" : "tv")
            }
          } header: {
            Text("资料库").foregroundStyle(sidebarInk.opacity(0.65))
          }
        }
        Section {
          ForEach(
            theme.settings.activeSidebar.filter { !theme.settings.hidden.contains($0) }, id: \.self
          ) { item in
            entry(item.route, item.rawValue, item.symbol)
          }
        } header: {
          Text("我的").foregroundStyle(sidebarInk.opacity(0.65))
        }
        if !store.data.playlists.isEmpty {
          Section {
            ForEach(store.data.playlists, id: \.id) { list in
              entry(.playlist(list.id), list.title, "play.rectangle.on.rectangle")
            }
          } header: {
            HStack {
              Text("播放列表").foregroundStyle(sidebarInk.opacity(0.65))
              Spacer()
              Button("管理播放列表", systemImage: "ellipsis.circle") { editing = true }
                .buttonStyle(MediaButtonStyle(.icon)).help("管理播放列表")
            }
          }
        }
        ForEach(libraries, id: \.id) { lib in
          SavedFilters(address: client.address, library: lib.id) { saved in
            if !saved.isEmpty {
              Section {
                ForEach(saved.keys.sorted(), id: \.self) { name in
                  entry(.smart(library: lib.id, name: name), name, "line.3.horizontal.decrease")
                }
              } header: {
                Text("智能列表 · " + lib.name).foregroundStyle(sidebarInk.opacity(0.65))
              }
            }
          }
        }
      }
      .listStyle(.inset).scrollContentBackground(.hidden).focusEffectDisabled()
      .environment(\.defaultMinListRowHeight, 34)
      .safeAreaInset(edge: .top, alignment: .leading) {
        MediaBrand().padding(.horizontal, 20).padding(.vertical, 12)
      }
      .safeAreaInset(edge: .bottom) {
        HStack {
          Button("家庭媒体库", systemImage: "server.rack") { connection = true }
            .lineLimit(1).help("连接与扫描")
          Spacer()
          Button("设置", systemImage: "gearshape") { styling = true }
            .labelStyle(.iconOnly).keyboardShortcut(",").help("设置")
        }.padding().buttonStyle(MediaCardButtonStyle()).background(.bar)
      }
    }
  #endif
}
