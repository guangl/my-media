import SwiftUI

func clockText(_ seconds: Double) -> String {
  let time = Int(min(31_536_000, max(0, seconds.isFinite ? seconds : 0)))
  return String(format: "%d:%02d:%02d", time / 3600, time / 60 % 60, time % 60)
}

public struct MediaHome: View {
  #if os(iOS) && DEBUG
    @State private var probeClip: Clip?
    @State private var probeEpisodes: [Clip] = []
  #endif
  let client: PlaybackClient
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var counts: LibraryCounts?
  @State private var library = ""
  @State private var showingAll: Bool
  @State private var search = ""
  @State private var offlineGroup = "work"
  @State private var recent: [String] = []
  private var searches: RecentSearches { RecentSearches(address: client.address) }
  @State private var refreshID = UUID()
  @State private var error = ""
  @State private var connecting = true
  @State private var panel: LibraryPanel?
  private let searching: Bool
  @FocusState private var focused: Bool
  public init(
    address: String, initialLibrary: String = "", searching: Bool = false, term: String = ""
  ) {
    client = PlaybackClient(address: address)
    _library = State(initialValue: initialLibrary)
    _showingAll = State(initialValue: initialLibrary.isEmpty)
    self.searching = searching
    _search = State(initialValue: term)
  }
  // The sidebar has already fetched and filtered this list. Start the catalog immediately.
  init(address: String, selectedID: String, visibleLibraries: [Mymedia_V1_Library]) {
    self.init(address: address, initialLibrary: selectedID)
    if visibleLibraries.contains(where: { $0.id == selectedID }) {
      _libraries = State(initialValue: visibleLibraries)
      _connecting = State(initialValue: false)
    }
  }

  public var body: some View {
    #if os(iOS) && DEBUG
      if let clip = client.handsetProbe {
        NavigationStack {
          if let probeClip {
            PlayerScreen(client: client, clip: probeClip, episodes: probeEpisodes, mode: "auto")
          } else {
            ProgressView().task(id: clip.id) {
              let item = (try? await client.clips([clip.id]).first) ?? clip
              probeEpisodes =
                (try? await EpisodeSection.load(
                  client: client, library: item.libraryID, clip: item
                ).rows) ?? []
              probeClip = item
            }
          }
        }
      } else {
        libraryView
      }
    #else
      libraryView
    #endif
  }

  private var libraryView: some View {
    NavigationStack {
      VStack(spacing: 0) {
        if connecting || !error.isEmpty, let mirror = LibraryMirror.shared,
          searching || !search.isEmpty
        {
          #if os(iOS)
            if !connecting && !search.isEmpty {
              Picker("本机结果分类", selection: $offlineGroup) {
                Text("作品").tag("work")
                Text("演职员").tag("person")
                Text("角色").tag("character")
                Text("分集").tag("episode")
              }.pickerStyle(.segmented).padding(.horizontal)
            }
            MirrorResults(
              client: client, mirror: mirror, term: search,
              reconnect: connecting ? nil : { reconnect() },
              group: search.isEmpty ? "" : offlineGroup
            )
            .id(offlineGroup)
          #else
            MirrorResults(
              client: client, mirror: mirror, term: search,
              reconnect: connecting ? nil : { reconnect() })
          #endif
        } else if connecting {
          ProgressView()
        } else if !error.isEmpty {
          Text(error).foregroundStyle(.secondary)
          Button("重新连接", action: reconnect)
        } else if let selected = libraries.first(where: { $0.id == library }) {
          #if os(iOS)
            if !searching && search.isEmpty {
              ScrollView {
                PhoneCatalog(
                  client: client, libraries: libraries, counts: counts, library: $library,
                  showingAll: $showingAll)
              }.background { Wallpaper() }
            } else {
              results(selected)
            }
          #else
            results(selected)
          #endif
        } else {
          if counts?.libraries.isEmpty == false {
            ContentUnavailableView(
              "暂无作品", systemImage: "film.stack",
              description: Text("媒体库扫描到内容后会自动显示。"))
          } else {
            EmptyLibrary(client: client)
          }
        }
      }
      #if os(macOS)
        .mediaPage()
        .navigationTitle(searching ? "搜索" : (libraries.first { $0.id == library }?.name ?? "媒体库"))
      #else
        .navigationTitle(searching ? "搜索" : "媒体库")
      #endif
      .searchable(text: $search, prompt: "搜索媒体库")
      .searchFocused($focused)
      .onAppear { if searching { focused = true } }
      .toolbar {
        Menu("媒体库选项", systemImage: "ellipsis.circle") {
          Button("刷新", systemImage: "arrow.clockwise", action: reconnect)
          Button("本机下载", systemImage: "arrow.down.circle") { panel = .downloads(.shared) }
        }.menuIndicator(.hidden).tint(.primary)
      }
      .sheet(item: $panel) { $0.content(client) }
      .searchSuggestions {
        if search.isEmpty && !recent.isEmpty {
          SearchSuggestions(terms: recent) { recent = searches.clear() }
        }
      }
      .onSubmit(of: .search) { recent = searches.remember(search) }
      .onAppear { recent = searches.values }
      .task(id: refreshID) { await connect() }
    }
  }

  private func reconnect() {
    connecting = true
    refreshID = UUID()
  }

  private func results(_ selected: Mymedia_V1_Library) -> some View {
    CatalogSearch(
      client: client, selected: selected, libraries: libraries, library: $library,
      search: search)
  }

  private func connect() async {
    guard connecting else { return }
    defer { if !Task.isCancelled { connecting = false } }
    do {
      let snapshot = try await ShelfStore.shared(client).directory.load()
      guard !Task.isCancelled else { return }
      counts = snapshot.counts
      libraries = snapshot.visible
      if !libraries.contains(where: { $0.id == library }) {
        library = libraries.first?.id ?? ""
      }
      error = ""
    } catch {
      if !Task.isCancelled { self.error = "请检查服务地址、网络和数据库连接。" }
    }
  }
}

struct EmptyLibrary: View {
  let client: PlaybackClient

  var body: some View {
    ContentUnavailableView(
      "暂无媒体库", systemImage: "film.stack",
      description: Text("请先在 Web 后台建库和扫描。"))
    #if os(macOS)
      if let url = URL(string: client.address)?.appending(path: "setup") {
        Link("打开媒体库管理", destination: url).padding(.bottom, 30)
      }
    #endif
  }
}

enum LibraryPanel: Identifiable {
  case cached(LibraryMirror?)
  case downloads(DownloadStore?)
  var id: String {
    switch self {
    case .cached: "cached"
    case .downloads: "downloads"
    }
  }

  @MainActor @ViewBuilder func content(_ client: PlaybackClient) -> some View {
    switch self {
    case .cached(let mirror):
      if let mirror {
        CachedLibrary(client: client, mirror: mirror)
      } else {
        Text("无法打开媒体资料缓存")
      }
    case .downloads(let store):
      if let store {
        DownloadsView(client: client, store: store)
      } else {
        Text("无法打开下载目录")
      }
    }
  }
}

struct LocalIndex: View {
  let client: PlaybackClient
  let library: String
  let item: Clip
  let kind: String
  @State var units: [Mymedia_V1_ContentUnit] = []
  @State var total = 0
  @State private var loading = false
  @State private var failed = false

  var body: some View {
    List {
      Section {
        Text(item.technical)
        if !item.summary.isEmpty { Text(item.summary) }
      }
      Section(kind == "music" ? "曲目" : kind == "comic" ? "页面" : "目录") {
        ForEach(units.indices, id: \.self) { index in
          let unit = units[index]
          VStack(alignment: .leading) {
            Text(unit.group.isEmpty ? unit.title : unit.group + " · " + unit.title)
            if kind == "music" {
              Text(clockText(Double(unit.startMs) / 1000)).font(.caption)
            } else if unit.line > 0 {
              Text("第 \(unit.line) 行").font(.caption)
            }
          }
        }
        if loading {
          ProgressView()
        } else if failed || units.count < total {
          Button(failed ? "读取失败，重试" : "加载更多") { Task { await load() } }
        }
      }
    }
    .navigationTitle(item.title)
    .task { if units.isEmpty { await load() } }
  }

  private func load() async {
    guard !loading else { return }
    loading = true
    defer { loading = false }
    var request = Mymedia_V1_CatalogRequest()
    request.libraryID = library
    request.contentsID = item.id
    request.offset = UInt32(units.count)
    do {
      let page = try await StatusClient.client(client.address).catalog(request: request).result
        .get()
      total = Int(page.total)
      units.append(contentsOf: page.contents)
      failed = false
    } catch { failed = true }
  }
}

/// Shared by the sidebar, home and library browser for one server.
/// Only overlapping requests share a result. A manual refresh always starts fresh after completion.
@MainActor
final class LibraryDirectory {
  struct Snapshot: Sendable {
    let libraries: [Mymedia_V1_Library]
    let counts: LibraryCounts?
    var visible: [Mymedia_V1_Library] { counts?.visible(libraries) ?? libraries }
  }

  private let fetch: @MainActor () async throws -> Snapshot
  private var pending: Task<Snapshot, Error>?

  init(fetch: @escaping @MainActor () async throws -> Snapshot) {
    self.fetch = fetch
  }

  convenience init(address: String) {
    self.init {
      async let counts = try? LibraryCounts.load(address)
      let listing = try await StatusClient.client(address).listLibraries(request: .init()).result
        .get()
      return await Snapshot(libraries: listing.libraries, counts: counts)
    }
  }

  func load() async throws -> Snapshot {
    try Task.checkCancellation()
    if let pending { return try await pending.value }
    let task = Task {
      defer { pending = nil }
      return try await fetch()
    }
    pending = task
    return try await task.value
  }
}

struct LibraryCounts: Decodable, Sendable {
  struct Entry: Decodable {
    let id: String
    let files: Int
    let works: Int?

    var caption: String {
      if let works, works > 0 { return "\(works) 部" }
      return "\(files) 个文件"
    }
  }

  let libraries: [Entry]

  func visible(_ sources: [Mymedia_V1_Library]) -> [Mymedia_V1_Library] {
    let empty = Set(libraries.filter { $0.files == 0 && ($0.works ?? 0) == 0 }.map(\.id))
    return sources.filter { !empty.contains($0.id) }
  }

  static func load(_ address: String) async throws -> Self {
    guard let url = URL(string: address)?.appending(path: "manage/summary") else {
      throw URLError(.badURL)
    }
    let request = URLRequest(
      url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 5)
    let (data, response) = try await URLSession.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode(Self.self, from: data)
  }
}
