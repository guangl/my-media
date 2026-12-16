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
  @State private var recent: [String] = []
  private var searches: RecentSearches { RecentSearches(address: client.address) }
  @State private var refreshID = UUID()
  @State private var error = ""
  @State private var connecting = true
  @State private var panel: LibraryPanel?
  private let searching: Bool
  @FocusState private var focused: Bool
  public init(address: String, initialLibrary: String = "", searching: Bool = false) {
    client = PlaybackClient(address: address)
    _library = State(initialValue: initialLibrary)
    _showingAll = State(initialValue: initialLibrary.isEmpty)
    self.searching = searching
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
        if connecting {
          ProgressView()
        } else if !error.isEmpty {
          Text(error).foregroundStyle(.secondary)
          Button("重新连接", action: reconnect)
        } else if let selected = libraries.first(where: { $0.id == library }) {
          #if os(iOS)
            if !searching && search.isEmpty {
              PhoneCatalog(
                client: client, libraries: libraries, counts: counts, library: $library,
                showingAll: $showingAll)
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
      }.navigationTitle(searching ? "搜索" : "媒体库")
        .searchable(text: $search, prompt: "名称、拼音、首字母、路径或来源 ID")
        .searchFocused($focused)
        .onAppear { if searching { focused = true } }
        .toolbar {
          Menu("媒体库选项", systemImage: "ellipsis.circle") {
            Button("刷新", systemImage: "arrow.clockwise", action: reconnect)
            Button("离线片库", systemImage: "internaldrive") { panel = .cached(.shared) }
            Button("本机下载", systemImage: "arrow.down.circle") { panel = .downloads(.shared) }
            Button("所有书签", systemImage: "bookmark") { panel = .bookmarks }
            Button("观看历史", systemImage: "clock.arrow.circlepath") { panel = .history }
          }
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
      let response = try await StatusClient.client(client.address).listLibraries(request: .init())
        .result.get()
      guard !Task.isCancelled else { return }
      let summary = try? await LibraryCounts.load(client.address)
      guard !Task.isCancelled else { return }
      counts = summary
      libraries = summary?.visible(response.libraries) ?? response.libraries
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
  case bookmarks, history
  var id: String {
    switch self {
    case .cached: "cached"
    case .downloads: "downloads"
    case .bookmarks: "bookmarks"
    case .history: "history"
    }
  }

  @MainActor @ViewBuilder func content(_ client: PlaybackClient) -> some View {
    switch self {
    case .cached(let mirror):
      if let mirror {
        CachedLibrary(client: client, mirror: mirror)
      } else {
        Text("无法打开离线片库")
      }
    case .downloads(let store):
      if let store {
        DownloadsView(client: client, store: store)
      } else {
        Text("无法打开下载目录")
      }
    case .bookmarks: BookmarkLibrary(client: client)
    case .history: HistoryView(client: client)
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
        if !item.reason.isEmpty { Text(item.reason).foregroundStyle(.secondary) }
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

struct LibraryCounts: Decodable {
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
