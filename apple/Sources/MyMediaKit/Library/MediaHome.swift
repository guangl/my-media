import SwiftUI

func clockText(_ seconds: Double) -> String {
  let time = Int(min(31_536_000, max(0, seconds.isFinite ? seconds : 0)))
  return String(format: "%d:%02d:%02d", time / 3600, time / 60 % 60, time % 60)
}

public struct MediaHome: View {
  let client: PlaybackClient
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var library = ""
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
          CatalogSearch(
            client: client, selected: selected, libraries: libraries, library: $library,
            search: search)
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

struct ClipDetail: View {
  @Environment(\.dismiss) private var dismiss
  @Environment(\.cinemaStyle) private var style
  @State private var posterAccent: Color?
  @Environment(\.colorScheme) private var scheme
  let client: PlaybackClient
  let library: String
  let clip: Clip
  @State private var episodes: [Clip] = []
  @State private var episodeRevision = 0
  @State private var resume = WatchReply()
  @State private var message = ""
  @State private var showing = false
  @State private var fromStart = false
  @State private var history = false
  @State private var mode = "auto"
  @State private var selected: Clip?
  private var item: Clip { selected ?? clip }
  private var canResume: Bool {
    resume.records.first.map { !$0.watched && $0.position > 0 } ?? false
  }
  private var store: ShelfStore { ShelfStore.shared(client) }
  private var columns: AnyLayout {
    #if os(macOS)
      AnyLayout(HStackLayout(alignment: .top, spacing: 48))
    #else
      AnyLayout(VStackLayout(alignment: .leading, spacing: 22))
    #endif
  }
  private var playbackOptions: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("播放设置").font(.title2.bold())
      VersionSelector(client: client, library: library, clip: item, selected: $selected)
      Text(item.technical).foregroundStyle(.secondary)
      Text(URL(fileURLWithPath: item.path).lastPathComponent).font(.caption)
      if let entry = resume.records.first {
        Text(entry.watched ? "已看完" : "上次看到 " + clockText(entry.position)).foregroundStyle(
          .secondary)
      }
      if let entry = resume.records.first, entry.itemID != item.id,
        let previous = episodes.first(where: { $0.id == entry.itemID && $0.playable })
      {
        Button("切换到上次播放的版本") { selected = previous }
      }
      Picker("播放方式", selection: $mode) {
        Text("自动选择").tag("auto")
        Text("原画直放").tag("direct")
        Text("仅换封装").tag("remux")
        Text("仅转音轨").tag("audio")
      }
      if canResume {
        Button("从头播放", systemImage: "arrow.counterclockwise") {
          fromStart = true
          showing = true
        }.disabled(!item.playable)
      }
      Menu("标记观看状态") {
        ForEach(["item", "season", "before", "series"], id: \.self) { scope in
          Menu(["item": "当前条目", "season": "本季", "before": "之前的集", "series": "整部作品"][scope] ?? "") {
            Button("已看") { mark(scope, true) }
            Button("未看") { mark(scope, false) }
          }
        }
      }
      Button("观看历史 · \(resume.count) 次") { history = true }
      NavigationLink("复核深检结果") {
        DeepReview(client: client, clip: item, mode: mode).id(item.id)
      }
      SourceDeletion(client: client, clip: item, episodes: episodes) { dismiss() }.id(item.id)
      if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
    }.buttonStyle(.borderless)
  }
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 20) {
        CinemaHero(client: client, item: item, detail: true) {
          Button {
            fromStart = false
            showing = true
          } label: {
            PlayPill(title: canResume ? "继续观看" : "播放")
          }
          .disabled(!item.playable).opacity(item.playable ? 1 : 0.5)
          ShelfActions(client: client, item: item, episodes: episodes, compact: true)
          DownloadButton(client: client, clip: item, episodes: episodes, compact: true)
        }
        VStack(alignment: .leading, spacing: 24) {
          if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
          columns {
            VStack(alignment: .leading, spacing: 12) {
              if !item.summary.isEmpty {
                Text("剧情简介").font(.title2.bold())
                Text(item.summary).lineSpacing(5).textSelection(.enabled)
                if !item.detail("summary").isEmpty && item.summary != item.detail("summary") {
                  DisclosureGroup("整部简介") { Text(item.detail("summary")) }
                }
              }
              CreditLinks(store: store, item: item)
              ClipInfo(item: item)
              WorkResources(client: client, clip: item)
              WorkExtras(client: client, library: library, item: item)
            }.frame(maxWidth: .infinity, alignment: .leading)
            playbackOptions.frame(maxWidth: .infinity, alignment: .leading)
          }
          if episodes.count > 1 {
            EpisodePicker(
              client: client, episodes: episodes, currentID: item.id, selected: $selected
            )
            .buttonStyle(.plain)
          }
        }.padding(.horizontal, Cinema.inset).padding(.bottom, 32)
      }
    }.background { Wallpaper() }
      .tint(posterAccent ?? style.accent ?? Cinema.tint(scheme))
      .task(id: style.posterTint ? item.thumbnail : "") {
        posterAccent = nil
        guard style.posterTint, item.thumbnail.hasPrefix("/images/"),
          let url = URL(string: client.address)?.appending(path: item.artwork(width: 240))
        else { return }
        let cached = try? await LibraryMirror.shared?.image(client.address, path: item.thumbnail)
        if let cached {
          posterAccent = AppearanceSettings.posterColor(cached)
        } else if let (data, _) = try? await URLSession.shared.data(from: url), !Task.isCancelled {
          posterAccent = AppearanceSettings.posterColor(data)
        }
      }
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
      #endif
      .navigationDestination(isPresented: $showing) {
        PlayerScreen(
          client: client, clip: item, episodes: episodes, mode: mode, fromStart: fromStart)
      }
      .sheet(
        isPresented: $history, onDismiss: { Task { await refresh() } },
        content: { HistoryView(client: client, item: item.id) }
      )
      .task(id: item.id) {
        resume = WatchReply()
        await refresh()
      }
      .onChange(of: showing) { _, visible in
        if !visible {
          Task {
            await refresh()
            episodeRevision += 1
          }
        }
      }
      .task(id: episodeRevision) {
        do {
          var req = Mymedia_V1_CatalogRequest()
          req.libraryID = library
          guard !clip.series.isEmpty else { return }
          req.skipStats = true
          req.includeProgress = true
          req.exactSeries = clip.series
          // Keep the query scoped on servers that predate exactSeries.
          req.query = clip.series
          var rows: [Clip] = []
          repeat {
            try Task.checkCancellation()
            let page = try await StatusClient.client(client.address).catalog(request: req).result
              .get()
            rows.append(contentsOf: page.items.filter { $0.series == clip.series })
            req.after = page.next
          } while !req.after.isEmpty
          episodes = rows.sorted { lhs, rhs in
            (Int(lhs.season) ?? 0, Int(lhs.episode) ?? 0, lhs.path) < (
              Int(rhs.season) ?? 0, Int(rhs.episode) ?? 0, rhs.path
            )
          }
        } catch { if !Task.isCancelled { message = "选集加载失败" } }
      }
  }
  func refresh() async {
    do {
      await ProgressJournal.shared.flush(client)
      let result = try await client.records("resume", item: item.id)
      if !Task.isCancelled { resume = result }
    } catch { message = "未能读取续播进度" }
  }
  func mark(_ scope: String, _ watched: Bool) {
    Task {
      var req = WatchRequest()
      req.action = "mark"
      req.itemID = item.id
      req.scope = scope
      req.watched = watched
      do {
        let reply = try await client.watch(req)
        episodeRevision += 1
        message = "更新了 \(reply.affected) 条观看状态"
        await refresh()
      } catch { message = "未能更新观看状态" }
    }
  }
}
