import MyMediaUI
import SwiftUI

#if os(macOS)
  import AppKit
#endif

enum MediaRoute: Hashable {
  case home, library, personal, favorites, downloads, search, settings
  case collection(String)
  case playlist(String)
  case smart(library: String, name: String)

  var hasSearchField: Bool {
    switch self {
    case .library, .collection, .search: true
    default: false
    }
  }
}

@MainActor final class CatalogLocations {
  struct Location {
    let y: CGFloat
    let batches: Int
    let byTitle: Bool
  }
  private var storage: [CatalogQuery: Location] = [:]
  func save(_ query: CatalogQuery, y: CGFloat, batches: Int, byTitle: Bool = false) {
    guard query.search.isEmpty, query.rules.order != "random", y.isFinite else { return }
    if y <= 0 && !byTitle {
      storage.removeValue(forKey: query)
      return
    }
    if storage.count >= 32, storage[query] == nil, let key = storage.keys.first {
      storage.removeValue(forKey: key)
    }
    storage[query] = Location(y: max(0, y), batches: batches, byTitle: byTitle)
  }
  func read(_ query: CatalogQuery) -> Location? { storage[query] }
}
extension EnvironmentValues {
  @Entry var catalogLocations: CatalogLocations?
}

public struct MediaShell: View {
  @State private var locations = CatalogLocations()
  let client: PlaybackClient
  private var store: ShelfStore { ShelfStore.shared(client) }
  @State private var route: MediaRoute = .home
  @State private var navigationID = UUID()
  @AppStorage("indexSpotlight") private var indexSpotlight = true
  @State private var playing = false
  @State private var narrowWindow = false
  @State private var narrowColumns: NavigationSplitViewVisibility = .detailOnly
  @State private var visibility: NavigationSplitViewVisibility = .all
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var editing = false
  @State private var connection = false
  @State private var styling = false
  @State private var updates = false
  @State private var searching = false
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
          columnVisibility: playing
            ? .constant(.detailOnly) : (narrowWindow ? $narrowColumns : $visibility)
        ) {
          sidebar.navigationSplitViewColumnWidth(min: 190, ideal: 218, max: 300)
        } detail: {
          section(route)
            .toolbar {
              if !route.hasSearchField {
                ToolbarItem(placement: .primaryAction) {
                  Button {
                    searching = true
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
        }.navigationSplitViewStyle(.balanced)
          // macOS retains pushed destinations in the split view, above the detail root.
          .id(route).id(navigationID)
          .environment(\.playerActive, $playing)
          .environment(\.catalogLocations, locations)
          .environment(\.colorScheme, appearance.scheme ?? scheme)
          .frame(minWidth: 560, minHeight: 410)
          .onGeometryChange(for: Bool.self) {
            $0.size.width < 760
          } action: { narrow in
            narrowWindow = narrow
          }
          .task(id: route == .home && !playing && !searching ? libraries.map(\.id) : []) {
            guard route == .home, !playing, !searching, !libraries.isEmpty else { return }
            do { try await Task.sleep(for: .seconds(1)) } catch { return }
            await CatalogPreviewStore.shared.prepareSidebar(libraries, address: client.address)
          }
          .sheet(isPresented: $searching) {
            searchPanel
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
          .sheet(isPresented: $connection) {
            ConnectionView(compact: true).mediaPanelTheme()
          }
          .sheet(isPresented: $editing) { PlaylistLibrary(store: store) }
          .onChange(of: store.data.playlists.map(\.id)) { old, new in
            if case .playlist(let id) = route, old.contains(id), !new.contains(id) { route = .home }
          }
      #else
        // Measure outside the tab bar so returning from a full-screen detail keeps the same hero height.
        GeometryReader { window in
          TabView(selection: $route) {
            Tab("首页", systemImage: "house", value: MediaRoute.home) { section(.home) }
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
      .sheet(isPresented: $updates) { UpdatePanel(server: client.address).mediaPanelTheme() }
      .background(
        WindowAppearance(selection: appearance)
          .task {
            while !Task.isCancelled {
              let response = try? await store.directory.load()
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
      .sheet(item: Bindable(PhoneActions.shared).destination) { target in
        PhoneDestination(client: client, target: target)
      }
    #endif
    .tint(theme.settings.accent ?? Cinema.tint(appearance.scheme ?? scheme))
    .environment(\.themeStore, theme)
    .environment(\.cinemaStyle, theme.settings)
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
        }.font(.caption).padding(8).background(.regularMaterial)
      }
    }
    .sheet(isPresented: $reviewingProgress) { RejectedProgress(client: client) }
    .task {
      while !Task.isCancelled {
        await ViewingClock.shared.refresh(client)
        do { try await Task.sleep(for: .seconds(60)) } catch { return }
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
    case .home: ShelfHome(address: client.address)
    case .library: MediaHome(address: client.address)
    case .search: MediaHome(address: client.address, searching: true)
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
              ContentUnavailableView("智能列表已移除", systemImage: "line.3.horizontal.decrease")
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
        ContentUnavailableView("无法打开下载目录", systemImage: "externaldrive.badge.xmark")
      }
    case .settings: ConnectionView().navigationTitle("连接与扫描")
    default: EmptyView()
    }
  }

  #if os(macOS)
    var searchPanel: some View {
      section(.search).mediaPanelSize(700, 480, minimum: 450)
        .safeAreaInset(edge: .bottom) {
          HStack {
            Spacer()
            Button("完成") { searching = false }.keyboardShortcut(.cancelAction)
          }.padding()
        }
    }

    private var sidebarInk: Color { (appearance.scheme ?? scheme) == .dark ? .white : .black }

    private var navigation: MacNavigation? {
      guard !playing, !styling, !searching, !connection, !editing, !updates, !reviewingProgress
      else { return nil }
      return MacNavigation(select: selectRoute, updates: { updates = true })
    }

    private func selectRoute(_ target: MediaRoute) {
      if target == .search {
        searching = true
        return
      }
      if narrowWindow { narrowColumns = .detailOnly }
      if route == target { navigationID = UUID() } else { route = target }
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
      .buttonStyle(.plain).help(title).listRowSeparator(.hidden)
      .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private var sidebar: some View {
      List {
        entry(.home, "首页", "house")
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
                .buttonStyle(.plain).labelStyle(.iconOnly).help("管理播放列表")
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
        }.padding().buttonStyle(.plain).background(.bar)
      }
    }
  #endif
}

#if os(macOS)
#endif

private struct SavedFilters<Content: View>: View {
  @AppStorage private var data: Data?
  let content: ([String: CatalogRules]) -> Content

  init(
    address: String, library: String,
    @ViewBuilder content: @escaping ([String: CatalogRules]) -> Content
  ) {
    _data = AppStorage(LibraryLists.key(address, library))
    self.content = content
  }

  var body: some View {
    let lists = data.flatMap { try? JSONDecoder().decode(LibraryLists.self, from: $0) }
    content(lists?.saved ?? [:])
  }
}

extension View {
  @ViewBuilder func mediaPage() -> some View {
    #if os(macOS)
      modifier(MediaPageEntrance())
    #else
      self
    #endif
  }
}

#if os(macOS)
  struct BackSwipe: NSViewRepresentable {
    let back: () -> Void
    func makeNSView(context: Context) -> Sensor { Sensor() }
    func updateNSView(_ view: Sensor, context: Context) { view.back = back }
    static func dismantleNSView(_ view: Sensor, coordinator: ()) { view.stop() }

    final class Sensor: NSView {
      var back: (() -> Void)?
      private var monitor: Any?
      private var distance: CGFloat?
      override func hitTest(_ point: NSPoint) -> NSView? { nil }
      func stop() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        distance = nil
        back = nil
      }
      override func viewDidMoveToWindow() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        guard window != nil else {
          monitor = nil
          return
        }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
          guard let self, let window = self.window, window === event.window, window.isKeyWindow,
            !self.isHiddenOrHasHiddenAncestor, event.hasPreciseScrollingDeltas,
            self.visibleRect.contains(self.convert(event.locationInWindow, from: nil))
          else { return event }
          if event.phase == .began {
            self.distance = nil
            var hit = window.contentView?.superview?.hitTest(event.locationInWindow)
            while let view = hit {
              if let scroll = view as? NSScrollView,
                (scroll.documentView?.bounds.width ?? 0) > scroll.contentSize.width + 1
              {
                return event
              }
              hit = view.superview
            }
            self.distance = 0
          }
          guard let distance = self.distance, event.phase == .began || event.phase == .changed
          else { return event }
          let dx = event.scrollingDeltaX * (event.isDirectionInvertedFromDevice ? 1 : -1)
          if abs(event.scrollingDeltaY) > abs(dx) || dx < 0 {
            self.distance = nil
            return event
          }
          self.distance = distance + dx
          if distance + dx > 90 {
            self.distance = nil
            self.back?()
            return nil
          }
          return event
        }
      }
    }
  }

  private struct PageReturn: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.isPresented) private var presented
    @Environment(\.playerActive) private var playing

    var body: some View {
      if presented && playing?.wrappedValue != true {
        BackSwipe { dismiss() }
      }
    }
  }

  private struct MediaPageEntrance: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.cinemaStyle) private var style
    @State private var entered = false

    func body(content: Content) -> some View {
      let moving = style.motion && !reduced && !entered
      content.opacity(moving ? 0.72 : 1)
        .background { if entered { PageReturn() } }
        .offset(y: moving ? 7 : 0)
        .onAppear {
          withAnimation(moving ? .smooth(duration: 0.21) : nil) { entered = true }
        }
        .onDisappear { entered = false }
    }
  }
#endif

#if os(macOS)
  struct MacNavigation {
    let select: (MediaRoute) -> Void
    let updates: () -> Void
  }

  struct MacTransport {
    let toggle: () -> Void
    let skip: (Int) -> Void
    let back: () -> Void
  }

  extension FocusedValues {
    @Entry var mediaNavigation: MacNavigation?
    @Entry var mediaTransport: MacTransport?
  }

  public struct MediaCommands: Commands {
    public init() {}
    @FocusedValue(\.mediaNavigation) private var navigation
    @FocusedValue(\.mediaTransport) private var transport
    public var body: some Commands {
      CommandGroup(after: .appInfo) {
        Button("检查更新…") { navigation?.updates() }.disabled(navigation == nil)
      }
      CommandMenu("导航") {
        Group {
          Button("搜索媒体库") { navigation?.select(.search) }.keyboardShortcut("k")
          Divider()
          Button("首页") { navigation?.select(.home) }.keyboardShortcut("1")
          Button("收藏") { navigation?.select(.favorites) }.keyboardShortcut("2")
          Button("下载") { navigation?.select(.downloads) }.keyboardShortcut("3")
        }.disabled(navigation == nil)
      }
      CommandMenu("播放") {
        Group {
          Button("播放或暂停") { transport?.toggle() }
          Button("快退") { transport?.skip(-1) }
          Button("快进") { transport?.skip(1) }
          Divider()
          Button("退出播放") { transport?.back() }.keyboardShortcut("[")
        }.disabled(transport == nil)
      }
    }
  }

  struct MacRelease: Decodable {
    let state: String
    let tag: String?
    func message(installed: String) -> String {
      if state == "disabled" { return "服务器未开启版本检查，可在发布页手动查看。" }
      guard ["available", "current"].contains(state), let tag else { return "暂时无法获取版本信息。" }
      let version = tag.hasPrefix("v") ? String(tag.dropFirst()) : tag
      return version.compare(installed, options: .numeric) == .orderedDescending
        ? "发现新版本 \(tag)" : "当前版本已是最新或更高版本。"
    }
  }

  private struct UpdatePanel: View {
    let server: String
    @Environment(\.dismiss) private var dismiss
    @State private var result: String?
    private var version: String {
      Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
    }
    var body: some View {
      VStack(spacing: 16) {
        Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 72, height: 72)
        Text("MyMedia \(version)").font(.title2.bold())
        if let result {
          Text(result).foregroundStyle(.secondary)
        } else {
          ProgressView("正在读取服务器版本信息")
        }
        HStack(spacing: 20) {
          Link("查看发布页", destination: URL(string: "https://github.com/guangl/my-media/releases")!)
          Button("完成") { dismiss() }.keyboardShortcut(.defaultAction)
        }
      }.padding(28).frame(minWidth: 320)
        .task {
          do {
            guard let url = URL(string: server)?.appending(path: "manage/release"), !version.isEmpty
            else { throw URLError(.badURL) }
            let (data, _) = try await URLSession.shared.data(
              for: URLRequest(url: url, timeoutInterval: 6))
            result = try JSONDecoder().decode(MacRelease.self, from: data).message(
              installed: version)
          } catch { result = "无法获取版本信息，可在发布页手动查看。" }
        }
    }
  }
#endif
