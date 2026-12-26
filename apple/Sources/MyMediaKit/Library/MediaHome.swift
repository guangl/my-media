import MyMediaAPI
import MyMediaUI
import SwiftUI

func clockText(_ seconds: Double) -> String {
  let time = Int(min(31_536_000, max(0, seconds.isFinite ? seconds : 0)))
  return String(format: "%d:%02d:%02d", time / 3600, time / 60 % 60, time % 60)
}

public struct MediaHome: View {
  @Environment(\.colorScheme) private var scheme
  #if os(iOS) && DEBUG
    @State private var probeClip: Clip?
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
  private let closeSearch: (() -> Void)?
  @FocusState private var focused: Bool
  public init(
    address: String, initialLibrary: String = "", searching: Bool = false, term: String = "",
    closeSearch: (() -> Void)? = nil
  ) {
    client = PlaybackClient(address: address)
    _library = State(initialValue: initialLibrary)
    _showingAll = State(initialValue: initialLibrary.isEmpty)
    self.searching = searching
    self.closeSearch = closeSearch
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
            PlayerScreen(
              client: client, clip: probeClip, episodes: [probeClip], mode: "auto",
              paged: probeClip.supportsEpisodes)
          } else {
            MediaLoading().task(id: clip.id) {
              let item = (try? await client.clips([clip.id]).first) ?? clip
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
      #if os(macOS)
        if let closeSearch {
          VStack(spacing: 16) {
            HStack(spacing: 12) {
              Button("返回", systemImage: "chevron.backward", action: closeSearch)
                .labelStyle(.iconOnly).buttonStyle(MediaButtonStyle(.icon)).help("返回")
              HStack(spacing: 10) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField("搜索媒体库", text: $search)
                  .textFieldStyle(.plain).font(.title3).focused($focused)
                  .onSubmit { recent = searches.remember(search) }
                if !search.isEmpty {
                  Button("清除", systemImage: "xmark.circle.fill") {
                    search = ""
                    focused = true
                  }
                  .labelStyle(.iconOnly).buttonStyle(MediaCardButtonStyle()).foregroundStyle(
                    .secondary)
                }
              }.padding(.horizontal, 14).frame(height: 42)
                .mediaFieldSurface(radius: 12)
            }.padding(.horizontal, 24).padding(.top, 20)
            if search.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
              if !recent.isEmpty {
                HStack {
                  Text("最近搜索").font(.headline)
                  Spacer()
                  Button("清空") { recent = searches.clear() }.buttonStyle(MediaButtonStyle(.inline))
                }.padding(.horizontal, 24)
                ScrollView {
                  LazyVStack(alignment: .leading, spacing: 16) {
                    ForEach(recent, id: \.self) { term in
                      Button {
                        search = term
                      } label: {
                        Label(term, systemImage: "clock").frame(
                          maxWidth: .infinity, alignment: .leading
                        )
                        .contentShape(Rectangle())
                      }.buttonStyle(MediaCardButtonStyle())
                    }
                  }.padding(.horizontal, 24)
                }
              }
              Spacer(minLength: 0)
            } else {
              libraryContent
            }
          }
          .navigationTitle("搜索")
          .onAppear {
            recent = searches.values
            focused = true
          }
          .onExitCommand { if search.isEmpty { closeSearch() } else { search = "" } }
          .task(id: refreshID) { await connect() }
        } else {
          standardLibrary
        }
      #else
        standardLibrary
      #endif
    }
  }

  private var libraryContent: some View {
    VStack(spacing: 0) {
      if connecting || !error.isEmpty, let mirror = LibraryMirror.shared,
        searching || !search.isEmpty
      {
        MirrorResults(
          client: client, mirror: mirror, term: search,
          reconnect: connecting ? nil : { reconnect() },
          library: showingAll ? nil : library, group: search.isEmpty ? "" : "work"
        )
        .id(showingAll ? "" : library)
      } else if connecting {
        MediaLoading()
      } else if !error.isEmpty {
        Text(error).foregroundStyle(.secondary)
        MediaRetry("重新连接", action: reconnect)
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
          MediaEmptyState(
            "暂无作品", systemImage: "film.stack",
            description: Text("媒体库扫描到内容后会自动显示。"))
        } else {
          EmptyLibrary(client: client)
        }
      }
    }
    #if os(macOS)
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
      .background(Cinema.surface(scheme))
    #endif
  }

  #if os(iOS)
    func phoneSearch(@ViewBuilder content: () -> some View) -> some View {
      MediaSearchLayout(
        "搜索媒体库", query: $search, autofocus: searching, recent: recent,
        clear: { recent = searches.clear() }, submit: { recent = searches.remember($0) },
        content: content)
    }
  #endif

  private var standardLibrary: some View {
    Group {
      #if os(macOS)
        libraryContent.mediaPage()
          .navigationTitle(searching ? "搜索" : (libraries.first { $0.id == library }?.name ?? "媒体库"))
          .searchable(text: $search, prompt: "搜索媒体库")
          .searchFocused($focused)
          .onAppear { if searching { focused = true } }
          .searchSuggestions {
            if search.isEmpty && !recent.isEmpty {
              SearchSuggestions(terms: recent) { recent = searches.clear() }
            }
          }
          .onSubmit(of: .search) { recent = searches.remember(search) }
      #else
        phoneSearch { libraryContent }
          .navigationTitle(searching ? "搜索" : "媒体库").navigationBarTitleDisplayMode(.inline)
      #endif
    }
    .toolbar {
      if search.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        Menu("媒体库选项", systemImage: "ellipsis.circle") {
          Button("刷新", systemImage: "arrow.clockwise", action: reconnect)
          Button("本机下载", systemImage: "arrow.down.circle") { panel = .downloads(.shared) }
        }.menuIndicator(.hidden).tint(.primary)
      }
    }
    .sheet(item: $panel) { $0.content(client) }
    .onAppear { recent = searches.values }
    .task(id: refreshID) { await connect() }
  }

  private func reconnect() {
    connecting = true
    refreshID = UUID()
  }

  private func results(_ selected: Mymedia_V1_Library) -> some View {
    CatalogSearch(
      client: client, selected: selected, libraries: libraries, library: $library,
      search: search, allLibraries: showingAll)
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
        if !showingAll && !library.isEmpty {
          error = "当前媒体库不可用。"
          return
        }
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
    MediaEmptyState(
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
        MediaEmptyState("无法打开媒体资料缓存", systemImage: "externaldrive.badge.xmark")
      }
    case .downloads(let store):
      if let store {
        DownloadsView(client: client, store: store)
      } else {
        MediaEmptyState("无法打开下载目录", systemImage: "externaldrive.badge.xmark")
      }
    }
  }
}
