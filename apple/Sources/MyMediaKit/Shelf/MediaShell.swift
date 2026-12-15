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
  static let background = Color(red: 0.055, green: 0.059, blue: 0.071)
  static func surface(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? background : Color(red: 0.976, green: 0.976, blue: 0.985)
  }
  static func tint(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? accent : Color(red: 0.72, green: 0.08, blue: 0.19)
  }
  static let accent = Color(red: 1, green: 0.43, blue: 0.46)
  #if os(macOS)
    static let inset: CGFloat = 36
  #else
    static let inset: CGFloat = 20
  #endif
}

struct MediaBrand: View {
  var body: some View {
    HStack(spacing: 7) {
      ZStack {
        Image(systemName: "play.fill").foregroundStyle(Cinema.accent).offset(x: -4)
        Image(systemName: "play.fill").foregroundStyle(.white.opacity(0.55)).offset(x: 4)
      }.accessibilityHidden(true)
      Text("MyMedia").kerning(-0.7)
    }.font(.title2.bold()).foregroundStyle(.primary)
  }
}

enum MediaRoute: Hashable {
  case home, library, favorites, downloads, history, search, settings
  case collection(String)
  case playlist(String)
}

public struct MediaShell: View {
  let client: PlaybackClient
  private var store: ShelfStore { ShelfStore.shared(client) }
  @State private var route: MediaRoute = .home
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var editing = false
  @State private var reviewingProgress = false
  @State private var theme: ThemeStore
  private var appearance: CinemaAppearance { theme.settings.appearance }
  @Environment(\.colorScheme) private var scheme

  public init(address: String) {
    client = PlaybackClient(address: address)
    _theme = State(initialValue: ThemeStore(address))
  }

  public var body: some View {
    Group {
      #if os(macOS)
        NavigationSplitView {
          sidebar.navigationSplitViewColumnWidth(min: 190, ideal: 218, max: 300)
        } detail: {
          section(route).id(route)
        }.navigationSplitViewStyle(.balanced)
          .frame(minWidth: 780, minHeight: 540)
          .sheet(isPresented: $editing) { PlaylistLibrary(store: store) }
          .task {
            if let response = try? await StatusClient.client(client.address).listLibraries(
              request: .init()
            ).result.get() {
              libraries = response.libraries
            }
          }
      #else
        TabView(selection: $route) {
          Tab("首页", systemImage: "house", value: MediaRoute.home) { section(.home) }
          Tab("媒体库", systemImage: "books.vertical", value: MediaRoute.library) { section(.library) }
          Tab("收藏", systemImage: "heart", value: MediaRoute.favorites) { section(.favorites) }
          Tab("下载", systemImage: "arrow.down.circle", value: MediaRoute.downloads) {
            section(.downloads)
          }
          Tab("搜索", systemImage: "magnifyingglass", value: MediaRoute.search, role: .search) {
            section(.search)
          }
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
          await BookmarkJournal.shared.flush(client)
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

  @ViewBuilder func section(_ target: MediaRoute) -> some View {
    switch target {
    case .home: ShelfHome(address: client.address)
    case .library: MediaHome(address: client.address)
    case .search: MediaHome(address: client.address, searching: true)
    case .favorites: FavoriteLibrary(store: store)
    case .downloads:
      if let downloads = DownloadStore.shared {
        DownloadsView(client: client, store: downloads, embedded: true)
      } else {
        ContentUnavailableView("无法打开下载目录", systemImage: "externaldrive.badge.xmark")
      }
    case .history: HistoryView(client: client, embedded: true)
    case .settings: ConnectionView()
    case .collection(let id): MediaHome(address: client.address, initialLibrary: id)
    case .playlist(let id): NavigationStack { PlaylistView(store: store, id: id) }
    }
  }

  #if os(macOS)
    private var sidebarInk: Color {
      (appearance.scheme ?? scheme) == .dark ? .white : .black
    }

    private func entry(_ target: MediaRoute, _ title: String, _ icon: String) -> some View {
      let selected = target == route
      return Button {
        route = target
      } label: {
        HStack(spacing: 12) {
          Image(systemName: icon).frame(width: 20).foregroundStyle(
            selected
              ? (theme.settings.accent ?? Cinema.tint(appearance.scheme ?? scheme))
              : sidebarInk.opacity(0.85))
          Text(title).lineLimit(1).fontWeight(selected ? .semibold : .regular)
          Spacer(minLength: 0)
        }.padding(.horizontal, 12).frame(minHeight: 39)
          .background(sidebarInk.opacity(selected ? 0.1 : 0), in: .rect(cornerRadius: 10))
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
          Button {
            route = .search
          } label: {
            HStack {
              Image(systemName: "magnifyingglass")
              Text("搜索")
              Spacer()
              Text("⌘ K").font(.caption)
            }
            .foregroundStyle(sidebarInk.opacity(0.8))
            .padding(.horizontal, 11).frame(height: 35)
            .background(sidebarInk.opacity(0.065), in: .rect(cornerRadius: 9))
            .overlay(RoundedRectangle(cornerRadius: 9).stroke(sidebarInk.opacity(0.1)))
          }.buttonStyle(.plain).keyboardShortcut("k").padding(.bottom, 14)
          entry(.home, "首页", "house")
          ForEach(theme.settings.sidebar.filter { !theme.settings.hidden.contains($0) }, id: \.self)
          { item in
            entry(item.route, item.rawValue, item.symbol)
          }
          if !libraries.isEmpty { heading("我的媒体库") }
          ForEach(libraries, id: \.id) { lib in
            entry(.collection(lib.id), lib.name, lib.kind == "movie" ? "film" : "tv")
          }
          heading("播放列表")
          ForEach(store.data.playlists, id: \.id) { list in
            entry(.playlist(list.id), list.title, "list.triangle")
          }
          Button("管理片单", systemImage: "plus") { editing = true }.buttonStyle(.plain).padding(12)
        }.font(.system(size: 15)).foregroundStyle(sidebarInk).padding(.horizontal, 14)
      }.background(
        (appearance.scheme ?? scheme) == .dark
          ? Color(red: 0.102, green: 0.108, blue: 0.126) : Color(white: 0.94)
      )
      .safeAreaInset(edge: .bottom) {
        Button {
          route = .settings
        } label: {
          HStack {
            Label("连接与扫描", systemImage: "server.rack")
            Spacer()
            Image(systemName: "gearshape")
          }
          .padding().contentShape(Rectangle())
        }.buttonStyle(.plain)
      }
    }
  #endif
}

struct FavoriteLibrary: View {
  let store: ShelfStore
  @State private var category = ""
  @State var cards = [String: Clip]()
  var body: some View {
    NavigationStack {
      List {
        Picker("收藏类型", selection: $category) {
          Text("全部").tag("")
          Text("作品").tag("work")
          Text("人物").tag("person")
          Text("角色").tag("character")
        }.pickerStyle(.segmented).labelsHidden()
        if !store.message.isEmpty { Text(store.message) }
        let favorites = store.data.favorites.filter { category.isEmpty || $0.kind == category }
        if favorites.isEmpty { ContentUnavailableView("暂无收藏", systemImage: "heart") }
        ForEach(favorites, id: \.self) { fav in
          NavigationLink {
            if !fav.tmdbPersonID.isEmpty {
              PersonDetails(store: store, id: fav.tmdbPersonID, name: fav.name)
            } else if !fav.bangumiCharacterID.isEmpty {
              CharacterDetails(store: store, id: fav.bangumiCharacterID, name: fav.name)
            } else if fav.kind != "work" {
              CreditProfile(store: store, person: fav)
            } else if let item = cards[fav.itemID] {
              ClipDetail(client: store.client, library: item.libraryID, clip: item)
            } else {
              Text("作品暂不可用")
            }
          } label: {
            HStack {
              if let item = cards[fav.itemID] {
                Thumbnail(client: store.client, clip: item, width: 240).frame(width: 54, height: 76)
                  .clipShape(.rect(cornerRadius: 6))
              }
              Text(fav.displayName)
            }
          }.contextMenu {
            Button("取消收藏") { Task { await store.change("unfavorite", favorite: fav) } }
          }
        }
      }.navigationTitle("收藏").task { await store.sync() }
        .task(id: store.data.favorites) {
          let ids = store.data.favorites.filter { $0.kind == "work" }.map(\.itemID)
          let clips = await store.available(ids)
          cards = Dictionary(clips.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        }
    }
  }
}
