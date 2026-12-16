import SwiftUI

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
  #if os(macOS)
    static let background = Color(red: 0.059, green: 0.063, blue: 0.078)
    static let accent = Color(red: 1, green: 0.43, blue: 0.46)
    static let inset: CGFloat = 36
  #else
    static let background = Color(red: 0.043, green: 0.059, blue: 0.078)
    static let accent = Color(red: 0.56, green: 0.93, blue: 0.85)
    static let inset: CGFloat = 20
  #endif
  static func surface(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? background : Color(red: 0.976, green: 0.976, blue: 0.985)
  }
  static func tint(_ scheme: ColorScheme) -> Color {
    #if os(macOS)
      scheme == .dark ? accent : Color(red: 0.72, green: 0.08, blue: 0.19)
    #else
      scheme == .dark ? accent : Color(red: 0, green: 0.4, blue: 0.34)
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
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var editing = false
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
        NavigationSplitView {
          sidebar.navigationSplitViewColumnWidth(min: 190, ideal: 218, max: 300)
        } detail: {
          section(route).id(route)
            .toolbar {
              if !route.hasSearchField {
                ToolbarItem(placement: .primaryAction) {
                  Button {
                    searching = true
                  } label: {
                    HStack {
                      Image(systemName: "magnifyingglass")
                      Text("搜索作品")
                      Spacer(minLength: 12)
                      Text("⌘F").font(.caption)
                    }.frame(idealWidth: 190, maxWidth: 230).foregroundStyle(.secondary)
                  }.keyboardShortcut("f").help("搜索作品")
                }
              }
            }
        }.navigationSplitViewStyle(.balanced)
          .frame(minWidth: 780, minHeight: 540)
          .sheet(isPresented: $searching) {
            searchPanel
          }
          .sheet(isPresented: $styling) {
            ViewingSettings(client: client).frame(minWidth: 750, minHeight: 550)
          }
          .sheet(isPresented: $editing) { PlaylistLibrary(store: store) }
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
            Tab("作品", systemImage: "film.stack", value: MediaRoute.library) { section(.library) }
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
    }.environment(\.colorScheme, appearance.scheme ?? scheme).preferredColorScheme(
      appearance.scheme
    ).tint(theme.settings.accent ?? Cinema.tint(appearance.scheme ?? scheme))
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
    case .library: NavigationStack { WorkBrowser(client: client) }
    case .search: NavigationStack { WorkBrowser(client: client, searching: true) }
    case .smart(let library, let name):
      NavigationStack {
        if let source = libraries.first(where: { $0.id == library }) {
          SavedFilters(address: client.address, library: library) { saved in
            if let rules = saved[name] {
              CatalogBrowser(
                client: client, kind: source.kind,
                query: CatalogQuery(
                  library: library, search: "", filter: rules.state, rules: rules),
                smartList: true
              ).id(rules).navigationTitle(name)
            } else {
              ContentUnavailableView("智能列表已移除", systemImage: "line.3.horizontal.decrease")
            }
          }
        }
      }
    case .collection(let id): MediaHome(address: client.address, initialLibrary: id)
    case .playlist(let id): NavigationStack { PlaylistView(store: store, id: id) }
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

    private var sidebarInk: Color {
      (appearance.scheme ?? scheme) == .dark ? .white : .black
    }

    private func entry(_ target: MediaRoute, _ title: String, _ icon: String) -> some View {
      let selected = target == route
      let tint = theme.settings.accent ?? Cinema.tint(appearance.scheme ?? scheme)
      return Button {
        route = target
      } label: {
        HStack(spacing: 10) {
          Image(systemName: icon).frame(width: 20)
          Text(title).lineLimit(1).fontWeight(selected ? .semibold : .regular)
          Spacer(minLength: 0)
        }.foregroundStyle(selected ? tint : sidebarInk.opacity(0.9))
          .padding(.horizontal, 12).frame(minHeight: 34)
          .background(tint.opacity(selected ? 0.14 : 0), in: .rect(cornerRadius: 10))
          .contentShape(Rectangle())
      }.buttonStyle(.plain).help(title).accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func heading(_ name: String) -> some View {
      Text(name).font(.system(size: 13, weight: .semibold)).foregroundStyle(
        sidebarInk.opacity(0.68)
      )
      .padding(.leading, 12).padding(.top, 22).padding(.bottom, 5)
    }

    private var sidebar: some View {
      ScrollView {
        VStack(alignment: .leading, spacing: 3) {
          MediaBrand().padding(.leading, 12).padding(.vertical, 19)
          entry(.home, "首页", "house")
          let visible = theme.settings.activeSidebar.filter { !theme.settings.hidden.contains($0) }
          ForEach(visible, id: \.self) { item in
            if item == .library || visible.first == item && !visible.contains(.library) {
              if item == .library { entry(.library, "作品", "film.stack") }
              collections
              heading("我的")
            }
            if item != .library {
              entry(item.route, item.rawValue, item.symbol)
            }
          }
          if visible.isEmpty { collections }
          Button {
            editing = true
          } label: {
            Label("播放列表", systemImage: "list.triangle")
              .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 12)
              .frame(minHeight: 34).contentShape(Rectangle())
          }.buttonStyle(.plain)
          ForEach(store.data.playlists, id: \.id) { list in
            entry(.playlist(list.id), list.title, "music.note.list")
          }
          ForEach(libraries, id: \.id) { lib in
            SavedFilters(address: client.address, library: lib.id) { saved in
              if !saved.isEmpty {
                heading("智能列表 · " + lib.name)
                ForEach(saved.keys.sorted(), id: \.self) { name in
                  entry(.smart(library: lib.id, name: name), name, "line.3.horizontal.decrease")
                }
              }
            }
          }
        }.font(.system(size: 15)).foregroundStyle(sidebarInk).padding(.horizontal, 14)
      }.background(
        (appearance.scheme ?? scheme) == .dark
          ? Color(red: 0.102, green: 0.108, blue: 0.126) : Color(white: 0.94)
      )
      .safeAreaInset(edge: .bottom) {
        HStack {
          Button {
            route = .settings
          } label: {
            Label("家庭媒体库", systemImage: "server.rack")
              .lineLimit(1).truncationMode(.middle)
          }.help("连接与扫描")
          Spacer()
          Button("设置", systemImage: "gearshape") { styling = true }
            .labelStyle(.iconOnly).keyboardShortcut(",").help("设置")
        }.padding().buttonStyle(.plain).overlay(alignment: .top) { Divider() }
      }
    }

    @ViewBuilder private var collections: some View {
      if !libraries.isEmpty {
        DisclosureGroup("按来源浏览") {
          ForEach(libraries, id: \.id) { lib in
            entry(.collection(lib.id), lib.name, lib.kind == "movie" ? "film" : "tv")
          }
        }.padding(.horizontal, 12)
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
