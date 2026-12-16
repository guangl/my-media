import SwiftUI

#if os(macOS)
  import AppKit
#endif

#if os(macOS)
  struct WindowAppearance: NSViewRepresentable {
    let selection: CinemaAppearance

    final class Anchor: NSView {
      var selection = CinemaAppearance.system {
        didSet { apply() }
      }

      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        apply()
      }

      private func apply() {
        guard let window else { return }
        let name: NSAppearance.Name? =
          switch selection {
          case .light: .aqua
          case .dark: .darkAqua
          case .system: nil
          }
        if window.appearance?.name != name {
          window.appearance = name.flatMap { NSAppearance(named: $0) }
        }
      }
    }

    func makeNSView(context: Context) -> Anchor { Anchor() }
    func updateNSView(_ view: Anchor, context: Context) { view.selection = selection }
    static func dismantleNSView(_ view: Anchor, coordinator: ()) { view.window?.appearance = nil }
  }
#endif

enum CinemaAppearance: String, CaseIterable, Codable {
  case dark = "深色"
  case light = "浅色"
  case system = "跟随系统"
  var scheme: ColorScheme? {
    switch self {
    case .dark: return .dark
    case .light: return .light
    case .system: return nil
    }
  }
}

enum Cinema {
  static let background = Color(red: 0.043, green: 0.059, blue: 0.078)
  static let accent = Color(red: 0.56, green: 0.93, blue: 0.85)
  #if os(macOS)
    static let inset: CGFloat = 36
  #else
    static let inset: CGFloat = 20
  #endif
  static func surface(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? background : Color(red: 0.976, green: 0.976, blue: 0.985)
  }
  static func tint(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? accent : Color(red: 0, green: 0.4, blue: 0.34)
  }
}

#if os(macOS)
  private struct PanelTheme: ViewModifier {
    @Environment(\.cinemaStyle) private var style
    @Environment(\.colorScheme) private var system
    func body(content: Content) -> some View {
      let scheme = style.appearance.scheme ?? system
      content.preferredColorScheme(scheme)
        .tint(style.accent ?? Cinema.tint(scheme))
        .background(Cinema.surface(scheme).ignoresSafeArea())
        .presentationBackground(Cinema.surface(scheme))
    }
  }
#endif

extension View {
  func mediaPanelTheme() -> some View {
    #if os(macOS)
      modifier(PanelTheme())
    #else
      self
    #endif
  }
}

struct MediaBrand: View {
  var body: some View {
    HStack(spacing: 7) {
      #if os(macOS)
        ZStack {
          Image(systemName: "play.fill").foregroundStyle(Cinema.accent).offset(x: -4)
          Image(systemName: "play.fill").foregroundStyle(.white.opacity(0.55)).offset(x: 4)
        }.accessibilityHidden(true)
      #endif
      Text("MyMedia").kerning(-0.7)
    }.font(.title2.bold()).foregroundStyle(.primary)
  }
}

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

public struct MediaShell: View {
  let client: PlaybackClient
  private var store: ShelfStore { ShelfStore.shared(client) }
  @State private var route: MediaRoute = .home
  @State private var navigationID = UUID()
  @State private var visibility: NavigationSplitViewVisibility = .all
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var editing = false
  @State private var connection = false
  @State private var styling = false
  @State private var searching = false
  @State private var reviewingProgress = false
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
        NavigationSplitView(columnVisibility: $visibility) {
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
        }.navigationSplitViewStyle(.balanced).id(route).id(navigationID)
          .environment(\.playerColumns, $visibility)
          .environment(\.colorScheme, appearance.scheme ?? scheme)
          .frame(minWidth: 780, minHeight: 540)
          .sheet(isPresented: $searching) {
            searchPanel
          }
          .disabled(styling)
          .accessibilityHidden(styling)
          .overlay {
            if styling {
              SettingsOverlay(client: client) { styling = false }
                .environment(\.colorScheme, appearance.scheme ?? scheme)
            }
          }
          .sheet(isPresented: $connection) {
            ConnectionView(compact: true).mediaPanelTheme()
          }
          .sheet(isPresented: $editing) { PlaylistLibrary(store: store) }
          .onChange(of: store.data.playlists.map(\.id)) { old, new in
            if case .playlist(let id) = route, old.contains(id), !new.contains(id) { route = .home }
          }
          .task {
            if let response = try? await StatusClient.client(client.address).listLibraries(
              request: .init()
            ).result.get() {
              let counts = try? await LibraryCounts.load(client.address)
              libraries = counts?.visible(response.libraries) ?? response.libraries
            }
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
        }
      #endif
    }
    .preferredColorScheme(appearance.scheme)
    #if os(macOS)
      .background(WindowAppearance(selection: appearance))
    #endif
    .tint(theme.settings.accent ?? Cinema.tint(appearance.scheme ?? scheme))
    .environment(\.themeStore, theme)
    .environment(\.cinemaStyle, theme.settings)
    .font(theme.settings.bodyFont)
    .transaction {
      if !theme.settings.motion {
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
              ).id(rules).navigationTitle(name)
            } else {
              ContentUnavailableView("智能列表已移除", systemImage: "line.3.horizontal.decrease")
            }
          }
        }
      }
    case .collection(let id): MediaHome(address: client.address, initialLibrary: id)
    case .playlist(let id):
      NavigationStack { PlaylistView(store: store, id: id, onDelete: { route = .home }) }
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
      section(.search).frame(minWidth: 700, minHeight: 480)
        .safeAreaInset(edge: .bottom) {
          HStack {
            Spacer()
            Button("完成") { searching = false }.keyboardShortcut(.cancelAction)
          }.padding()
        }
    }

    private var sidebarInk: Color { (appearance.scheme ?? scheme) == .dark ? .white : .black }

    private func entry(_ target: MediaRoute, _ title: String, _ icon: String) -> some View {
      let selected = route == target
      return Button {
        if route == target { navigationID = UUID() } else { route = target }
      } label: {
        Label(title, systemImage: icon)
          .lineLimit(1).fontWeight(selected ? .semibold : .regular)
          .foregroundStyle(sidebarInk)
          .padding(.horizontal, 8)
          .frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
          .background(
            sidebarInk.opacity(selected ? 0.09 : 0), in: RoundedRectangle(cornerRadius: 8)
          )
          .contentShape(Rectangle())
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
