import SwiftUI

func clockText(_ seconds: Double) -> String {
  let time = Int(min(31_536_000, max(0, seconds.isFinite ? seconds : 0)))
  return String(format: "%d:%02d:%02d", time / 3600, time / 60 % 60, time % 60)
}

public struct MediaHome: View {
  let client: PlaybackClient
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var library = ""
  @State private var showingAll: Bool
  @State private var search = ""
  @State private var recent: [String] = []
  private var searches: RecentSearches { RecentSearches(address: client.address) }
  @State private var refreshID = UUID()
  @State private var error = ""
  @State private var connecting = true
  @State private var showHistory = false
  @State private var showBookmarks = false
  @State private var downloads = false
  @State private var cached = false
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
        NavigationStack { PlayerScreen(client: client, clip: clip, episodes: [], mode: "auto") }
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
          Button("重新连接") {
            connecting = true
            refreshID = UUID()
          }
        } else if let selected = libraries.first(where: { $0.id == library }) {
          #if os(iOS)
            if !searching && search.isEmpty {
              PhoneCatalog(
                client: client, libraries: libraries, library: $library, showingAll: $showingAll)
            } else {
              results(selected)
            }
          #else
            results(selected)
          #endif
        } else {
          ContentUnavailableView(
            "暂无媒体库", systemImage: "film.stack",
            description: Text("请先在 Web 后台建库和扫描。"))
          #if os(macOS)
            if let url = URL(string: client.address)?.appending(path: "setup") {
              Link("打开媒体库管理", destination: url).padding(.bottom, 30)
            }
          #endif
        }
      }.navigationTitle(searching ? "搜索" : "媒体库")
        .searchable(text: $search, prompt: "名称、拼音、首字母、路径或来源 ID")
        .searchFocused($focused)
        .onAppear { if searching { focused = true } }
        .toolbar {
          Menu("媒体库选项", systemImage: "ellipsis.circle") {
            Button("刷新", systemImage: "arrow.clockwise") {
              connecting = true
              refreshID = UUID()
            }
            Button("离线片库", systemImage: "internaldrive") { cached = true }
            Button("本机下载", systemImage: "arrow.down.circle") { downloads = true }
            Button("所有书签", systemImage: "bookmark") { showBookmarks = true }
            Button("观看历史", systemImage: "clock.arrow.circlepath") { showHistory = true }
          }
        }
        .sheet(isPresented: $cached) {
          if let mirror = LibraryMirror.shared {
            CachedLibrary(client: client, mirror: mirror)
          } else {
            Text("无法打开离线片库")
          }
        }
        .sheet(isPresented: $downloads) {
          if let store = DownloadStore.shared {
            DownloadsView(client: client, store: store)
          } else {
            Text("无法打开下载目录")
          }
        }
        .sheet(isPresented: $showBookmarks) { BookmarkLibrary(client: client) }
        .sheet(isPresented: $showHistory) { HistoryView(client: client) }
        .searchSuggestions {
          if search.isEmpty && !recent.isEmpty {
            ForEach(recent, id: \.self) { term in
              Label(term, systemImage: "clock").searchCompletion(term)
            }
            Button("清空搜索历史") {
              searches.clear()
              recent = []
            }
          }
        }
        .onSubmit(of: .search) {
          searches.remember(search)
          recent = searches.values
        }
        .onAppear { recent = searches.values }
        .task(id: refreshID) { await connect() }
    }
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
      libraries = response.libraries
      if !libraries.contains(where: { $0.id == library }) {
        library = libraries.first?.id ?? ""
      }
      error = ""
    } catch {
      if !Task.isCancelled { self.error = "请检查服务地址、网络和数据库连接。" }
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
