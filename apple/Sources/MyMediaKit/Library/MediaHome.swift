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
  public init(address: String) { client = PlaybackClient(address: address) }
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
        }
      }.navigationTitle("媒体库")
        .searchable(text: $search, prompt: "名称、拼音、首字母、路径或来源 ID")
        .toolbar {
          Button("刷新", systemImage: "arrow.clockwise") {
            connecting = true
            refreshID = UUID()
          }
          Button("所有书签", systemImage: "bookmark") { showBookmarks = true }
          Button("观看历史", systemImage: "clock.arrow.circlepath") { showHistory = true }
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
    }.task {
      while !Task.isCancelled {
        await ProgressJournal.shared.flush(client)
        await BookmarkJournal.shared.flush(client)
        do { try await Task.sleep(for: .seconds(10)) } catch { return }
      }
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
  @State private var units: [Mymedia_V1_ContentUnit] = []
  @State private var total = 0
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

struct Thumbnail: View {
  let client: PlaybackClient
  let clip: Clip
  var width = 480
  var body: some View {
    ZStack {
      Color.indigo.opacity(0.2)
      if !clip.thumbnail.isEmpty {
        let url = URL(string: client.address)?.appending(path: clip.artwork(width: width))
        AsyncImage(url: url) { image in
          image.resizable().scaledToFit()
        } placeholder: {
          Image(systemName: "film")
        }
      } else {
        Image(systemName: "film").font(.title2)
      }
    }
  }
}

struct ClipDetail: View {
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
  var body: some View {
    List {
      Thumbnail(client: client, clip: item, width: 960).aspectRatio(
        item.hasPoster ? 2 / 3 : 16 / 9, contentMode: .fit
      ).frame(maxHeight: 440).clipShape(
        .rect(cornerRadius: 12))
      Section {
        Text(item.display).font(.title2.bold())
        if !item.detail("episodeTitle").isEmpty { Text(item.detail("episodeTitle")).bold() }
        if !item.detail("summary").isEmpty { Text(item.detail("summary")) }
        if !item.detail("episodeSummary").isEmpty
          && item.detail("episodeSummary") != item.detail("summary")
        {
          Text(item.detail("episodeSummary"))
        }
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
        let canResume = resume.records.first.map { !$0.watched && $0.position > 0 } ?? false
        Button(canResume ? "继续观看" : "播放", systemImage: "play.fill") {
          fromStart = false
          showing = true
        }.buttonStyle(.borderedProminent).disabled(!item.playable)
        if canResume {
          Button("从头播放", systemImage: "arrow.counterclockwise") {
            fromStart = true
            showing = true
          }.disabled(!item.playable)
        }
        Menu("标记观看状态") {
          ForEach(["item", "season", "before", "series"], id: \.self) { scope in
            Menu(["item": "当前条目", "season": "本季", "before": "之前的集", "series": "整部作品"][scope] ?? "")
            {
              Button("已看") { mark(scope, true) }
              Button("未看") { mark(scope, false) }
            }
          }
        }
        Button("观看历史 · \(resume.count) 次") { history = true }
        if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
      }
      ClipInfo(item: item)
      if episodes.count > 1 {
        EpisodePicker(client: client, episodes: episodes, currentID: item.id, selected: $selected)
      }
    }
    .navigationTitle("影片详情")
    .navigationDestination(isPresented: $showing) {
      PlayerScreen(client: client, clip: item, episodes: episodes, mode: mode, fromStart: fromStart)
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

struct HistoryView: View {
  let client: PlaybackClient
  var item = ""
  @Environment(\.dismiss) private var dismiss
  @State private var result = WatchReply()
  @State private var chosen = Set<String>()
  @State private var confirm = false
  @State private var error = ""
  var body: some View {
    NavigationStack {
      List {
        Text("\(result.count) 次观看 · 累计 " + clockText(result.elapsed))
        if !result.first.isEmpty {
          Text("首次 " + result.first.prefix(19) + "\n最近 " + result.latest.prefix(19)).font(.caption)
        }
        if !error.isEmpty { Text(error) }
        ForEach(result.records, id: \.session) { row in
          Button {
            if !chosen.insert(row.session).inserted { chosen.remove(row.session) }
          } label: {
            HStack {
              Image(systemName: chosen.contains(row.session) ? "checkmark.circle.fill" : "circle")
              VStack(alignment: .leading) {
                Text(row.title)
                Text(
                  String(row.started.prefix(19)) + " · " + row.device + " · "
                    + clockText(row.elapsed)
                ).font(.caption)
              }
            }
          }
        }
        if !result.next.isEmpty { Button("加载更多") { Task { await load(result.next) } } }
      }.navigationTitle("观看历史")
        .toolbar {
          Button("删除所选") { confirm = true }.disabled(chosen.isEmpty || chosen.count > 100)
          Button("完成") { dismiss() }
        }
        .confirmationDialog("删除所选观看记录？续播位置会保留。", isPresented: $confirm) {
          Button("删除", role: .destructive) {
            Task {
              var req = WatchRequest()
              req.action = "remove"
              req.sessions = Array(chosen)
              do {
                _ = try await client.watch(req)
                chosen = []
                await load("")
              } catch { self.error = "删除失败" }
            }
          }
        }
        .task { await load("") }
    }.frame(minWidth: 300, minHeight: 360)
  }
  func load(_ after: String) async {
    do {
      var page = try await client.records("history", item: item, after: after)
      if !after.isEmpty { page.records = result.records + page.records }
      result = page
    } catch { self.error = "无法读取观看历史" }
  }
}
