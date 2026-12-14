import SwiftUI

func clockText(_ seconds: Double) -> String {
  let time = Int(min(31_536_000, max(0, seconds.isFinite ? seconds : 0)))
  return String(format: "%d:%02d:%02d", time / 3600, time / 60 % 60, time % 60)
}

extension Mymedia_V1_CatalogItem {
  var display: String {
    title + (episode.isEmpty ? "" : " · S" + season + " E" + episode)
  }
  var summary: String {
    for key in ["episodeSummary", "summary"] {
      if let field = fields.first(where: { $0.key == key }), !field.value.isEmpty {
        return field.value
      }
    }
    return ""
  }
}

public struct MediaHome: View {
  let client: PlaybackClient
  @State private var libraries: [Mymedia_V1_Library] = []
  @State private var library = ""
  @State private var clips: [Clip] = []
  @State private var search = ""
  @State private var next = ""
  @State private var error = ""
  @State private var loading = false
  @State private var generation = UUID()
  @State private var showHistory = false
  public init(address: String) { client = PlaybackClient(address: address) }
  public var body: some View {
    NavigationStack {
      List {
        if !libraries.isEmpty {
          Picker("媒体库", selection: $library) {
            ForEach(libraries, id: \.id) { lib in Text(lib.name).tag(lib.id) }
          }
          .pickerStyle(.menu)
        }
        if !error.isEmpty {
          Text(error).foregroundStyle(.secondary)
          Button("重新连接") { Task { await connect() } }
        } else if loading {
          ProgressView()
        } else if clips.isEmpty {
          ContentUnavailableView(
            "暂无媒体", systemImage: "film.stack", description: Text("在 Web 后台建库和扫描，或更换搜索词。"))
        }
        ForEach(clips, id: \.id) { clip in
          NavigationLink {
            if let kind = libraries.first(where: { $0.id == library })?.kind,
              ["music", "novel", "comic"].contains(kind)
            {
              LocalIndex(client: client, library: library, item: clip, kind: kind)
            } else {
              ClipDetail(client: client, library: library, clip: clip)
            }
          } label: {
            HStack(spacing: 14) {
              Thumbnail(client: client, clip: clip).frame(width: 112, height: 64).clipShape(
                .rect(cornerRadius: 7))
              VStack(alignment: .leading, spacing: 6) {
                Text(clip.display).font(.headline)
                Text(clip.reason.isEmpty ? clip.technical : clip.reason).font(.caption)
                  .foregroundStyle(
                    .secondary
                  ).lineLimit(2)
              }
            }.padding(.vertical, 4)
          }
        }
        if !next.isEmpty {
          Button("加载更多") { Task { await load(after: next) } }.disabled(loading)
        }
      }.navigationTitle("媒体库")
        .searchable(text: $search, prompt: "名称、文件路径或来源 ID")
        .toolbar {
          Button("刷新", systemImage: "arrow.clockwise") { Task { await connect() } }
          Button("观看历史", systemImage: "clock.arrow.circlepath") { showHistory = true }
        }
        .sheet(isPresented: $showHistory) { HistoryView(client: client) }
        .task { await connect() }
        .task(id: [library, search]) {
          guard !library.isEmpty else { return }
          do {
            try await Task.sleep(for: .milliseconds(250))
            await load()
          } catch {}
        }
    }.task {
      while !Task.isCancelled {
        await ProgressJournal.shared.flush(client)
        do { try await Task.sleep(for: .seconds(10)) } catch { return }
      }
    }
  }

  private func connect() async {
    do {
      let response = try await StatusClient.client(client.address).listLibraries(request: .init())
        .result.get()
      libraries = response.libraries
      if !libraries.contains(where: { $0.id == library }) {
        library = libraries.first?.id ?? ""
        clips = []
      } else {
        await load()
      }
      error = ""
    } catch { self.error = "请检查服务地址、网络和数据库连接。" }
  }

  private func load(after: String = "") async {
    let token = UUID()
    generation = token
    loading = true
    if after.isEmpty {
      next = ""
      clips = []
    }
    defer { if token == generation { loading = false } }
    var req = Mymedia_V1_CatalogRequest()
    req.libraryID = library
    req.query = search
    req.after = after
    do {
      let response = try await StatusClient.client(client.address).catalog(request: req).result
        .get()
      guard token == generation, !Task.isCancelled else { return }
      clips.append(contentsOf: response.items)
      next = response.next
      error = ""
    } catch { if !Task.isCancelled && token == generation { self.error = "读取片库失败，请重试。" } }
  }
}

private struct LocalIndex: View {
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
  var body: some View {
    ZStack {
      Color.indigo.opacity(0.2)
      if !clip.thumbnail.isEmpty {
        AsyncImage(url: URL(string: client.address)?.appending(path: clip.thumbnail)) { image in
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
  @State private var resume = WatchReply()
  @State private var message = ""
  @State private var showing = false
  @State private var history = false
  @State private var mode = "auto"
  @State private var selected: Clip?
  private var item: Clip { selected ?? clip }
  var body: some View {
    List {
      Thumbnail(client: client, clip: item).aspectRatio(16 / 9, contentMode: .fit).clipShape(
        .rect(cornerRadius: 12))
      Section {
        Text(item.display).font(.title2.bold())
        if !item.summary.isEmpty { Text(item.summary) }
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
        Button("播放", systemImage: "play.fill") { showing = true }.buttonStyle(.borderedProminent)
          .disabled(!item.playable)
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
      if episodes.count > 1 {
        Section("选集与版本") {
          ForEach(episodes, id: \.id) { row in
            Button {
              selected = row
            } label: {
              HStack {
                Image(systemName: item.id == row.id ? "checkmark.circle.fill" : "circle")
                Text(URL(fileURLWithPath: row.path).lastPathComponent)
              }
            }.disabled(!row.playable)
          }
        }
      }
    }
    .navigationTitle("影片详情")
    .navigationDestination(isPresented: $showing) {
      PlayerScreen(client: client, clip: item, episodes: episodes, mode: mode)
    }
    .sheet(
      isPresented: $history, onDismiss: { Task { await refresh() } },
      content: { HistoryView(client: client, item: item.id) }
    )
    .task(id: item.id) { await refresh() }
    .onChange(of: showing) { _, visible in if !visible { Task { await refresh() } } }
    .task {
      do {
        var req = Mymedia_V1_CatalogRequest()
        req.libraryID = library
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
      } catch { message = "选集加载失败" }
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
