import ImageIO
import SwiftUI

struct DownloadFlow {
  var selecting = false
  var managing = false
  private var submitted = false

  mutating func open() { selecting = true }

  mutating func submit(_ clips: [Clip], enqueue: ([Clip]) -> Void) {
    enqueue(clips)
    submitted = true
  }

  mutating func closeSelection() {
    managing = submitted
    submitted = false
  }
}

struct DownloadButton: View {
  let client: PlaybackClient
  let clip: Clip
  let episodes: [Clip]
  var compact = false
  @State private var flow = DownloadFlow()
  var body: some View {
    if let store = DownloadStore.shared {
      Button {
        flow.open()
      } label: {
        if compact {
          CinemaCircle(title: "下载到本机", icon: "arrow.down.to.line")
        } else {
          Label("下载到本机", systemImage: "arrow.down.circle")
        }
      }
      .disabled(!clip.playable)
      .sheet(
        isPresented: $flow.selecting,
        onDismiss: { flow.closeSelection() },
        content: {
          DownloadSelection(clip: clip, episodes: episodes, client: client) { selected in
            flow.submit(selected) { store.enqueue($0, server: client.address) }
          }
        }
      )
      .sheet(isPresented: $flow.managing) { DownloadsView(client: client, store: store) }
    }
  }
}

struct DownloadSelection: View {
  let clip: Clip
  let episodes: [Clip]
  let client: PlaybackClient?
  let submit: ([Clip]) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var selected = Set<String>()
  enum Scope { case current, season, series, custom }
  @State private var scope: Scope
  @State private var version = ""
  @State private var alternatives = [Clip]()
  @State private var files: [Versions.File] = []

  init(
    clip: Clip, episodes: [Clip], client: PlaybackClient? = nil, scope: Scope = .current,
    submit: @escaping ([Clip]) -> Void
  ) {
    self.clip = clip
    self.episodes = episodes
    self.client = client
    self.submit = submit
    _version = State(initialValue: clip.id)
    _scope = State(initialValue: scope)
  }

  var rows: [Clip] {
    var seen = Set<String>()
    return ([clip] + episodes + alternatives).filter {
      $0.playable && seen.insert($0.id).inserted
    }
  }

  private var choices: [Clip] {
    rows.filter { row in row.id == clip.id || files.contains { $0.id == row.id } }
  }

  func selection(for scope: Scope, preferred: Clip, custom: Set<String>) -> [Clip] {
    switch scope {
    case .current: return [preferred]
    case .custom: return rows.filter { custom.contains($0.id) }
    case .season, .series:
      let candidates = rows.filter { scope == .series || $0.season == clip.season }
      let ids = Self.versions(candidates, preferred: preferred)
      return candidates.filter { ids.contains($0.id) }
    }
  }

  private func readVersions() async {
    guard let client,
      let report = try? await Versions.read(
        client.address, library: clip.libraryID, item: clip.id, rate: 0)
    else { return }
    let ids = report.versions.filter(\.playable).map(\.id)
    let missing = Set(ids).subtracting(rows.map(\.id))
    let clips = (try? await client.clips(Array(missing))) ?? []
    guard !Task.isCancelled else { return }
    files = report.versions
    alternatives = clips.filter { missing.contains($0.id) && $0.libraryID == clip.libraryID }
  }

  static func versions(_ rows: [Clip], preferred: Clip) -> Set<String> {
    var seen = Set<String>()
    var result = Set<String>()
    for row in [preferred] + rows where row.playable {
      let group = row.episode.isEmpty ? row.id : row.season + "-" + row.episode
      if seen.insert(group).inserted { result.insert(row.id) }
    }
    return result
  }

  var body: some View {
    let preferred = choices.first { $0.id == version } ?? clip
    let chosen = selection(for: scope, preferred: preferred, custom: selected)
    NavigationStack {
      List {
        Section {
          Picker("范围", selection: $scope) {
            Text(clip.episode.isEmpty ? "当前电影" : "当前集").tag(Scope.current)
            if !clip.episode.isEmpty && !episodes.isEmpty {
              Text("整季").tag(Scope.season)
              Text("整部作品").tag(Scope.series)
            }
            if rows.count > 1 { Text("自选文件").tag(Scope.custom) }
          }
          if scope != .custom {
            Picker(scope == .current ? "版本" : "当前集版本", selection: $version) {
              ForEach(choices, id: \.id) { row in
                Text(URL(fileURLWithPath: row.path).lastPathComponent).tag(row.id)
              }
            }
          }
        } header: {
          Text(clip.display)
        } footer: {
          Text("自动附带可用字幕、海报和作品资料")
          if scope == .season || scope == .series {
            Text("其他集各选一个可播放的原文件，可用自选文件逐项调整。")
          }
        }
        if scope == .custom {
          ForEach(rows, id: \.id) { item in
            Button {
              if !selected.insert(item.id).inserted { selected.remove(item.id) }
            } label: {
              Label(
                URL(fileURLWithPath: item.path).lastPathComponent,
                systemImage: selected.contains(item.id) ? "checkmark.circle.fill" : "circle")
            }
          }
        }
        Section {
          LabeledContent("已选择", value: "\(chosen.count) 个视频")
          if chosen.count == 1, let file = files.first(where: { $0.id == chosen.first?.id }) {
            Text(file.summary).font(.caption).foregroundStyle(.secondary)
          }
          if let bytes = DownloadStore.shared?.available {
            LabeledContent(
              "本机可用", value: ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file))
          }
        }
      }
      .navigationTitle("下载到" + Versions.device)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("关闭", systemImage: "xmark") { dismiss() }
        }
      }
      .safeAreaInset(edge: .bottom) {
        Button {
          dismiss()
          submit(chosen)
        } label: {
          Text("开始下载").font(.headline).frame(maxWidth: .infinity, minHeight: 40)
        }.buttonStyle(.borderedProminent).disabled(chosen.isEmpty).padding()
      }
    }
    .onChange(of: scope) { old, new in
      if new == .custom {
        selected = Set(selection(for: old, preferred: preferred, custom: selected).map(\.id))
      }
    }
    .task { await readVersions() }
    .frame(minWidth: 300, minHeight: 360)
    #if os(iOS)
      .presentationDetents([.medium, .large])
    #endif
  }
}

struct DownloadsView: View {
  let client: PlaybackClient
  let store: DownloadStore
  var embedded = false
  @State private var rows: [OfflineCopy] = []
  @State private var search = ""
  @State private var offset = 0
  @State private var more = false
  @State private var removing: OfflineCopy?
  @Environment(\.dismiss) private var dismiss
  @AppStorage("removeWatchedDownloads") private var automatic = false

  var body: some View {
    NavigationStack {
      List {
        Section {
          if let free = store.available {
            Text("本机可用 " + ByteCountFormatter.string(fromByteCount: free, countStyle: .file))
          }
          Toggle("看完后自动移除本地副本", isOn: $automatic)
          if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
        }
        if rows.isEmpty { Text("没有匹配的下载").foregroundStyle(.secondary) }
        ForEach(rows, id: \.key) { row in
          VStack(alignment: .leading, spacing: 8) {
            if let file = store.localFile(row), let clip = row.clip {
              NavigationLink {
                PlayerScreen(
                  client: client, clip: clip,
                  episodes: queue(for: clip, from: rows), mode: "auto", exactVersion: true)
              } label: {
                HStack {
                  if let data = row.poster,
                    let image = CGImageSourceCreateWithData(data as CFData, nil),
                    let poster = CGImageSourceCreateImageAtIndex(image, 0, nil)
                  {
                    Image(decorative: poster, scale: 1).resizable().scaledToFit().frame(
                      width: 64, height: 80)
                  }
                  VStack(alignment: .leading) {
                    Text(row.title)
                    Text(row.watched ? "已看" : "本地播放 · " + clockText(row.position)).font(.caption)
                    Text(clip.summary).lineLimit(2).font(.caption)
                  }
                }.id(file)
              }
            } else {
              Text(row.title)
              if row.size > 0 { ProgressView(value: Double(row.received), total: Double(row.size)) }
              if !row.problem.isEmpty {
                Text(row.problem).font(.caption).foregroundStyle(.secondary)
              }
            }
            if let clip = row.clip {
              Text(URL(fileURLWithPath: clip.path).lastPathComponent).font(.caption)
            }
            if let clip = row.clip, store.localFile(row) != nil {
              OfflineMarkButton(client: client, clip: clip, copy: row)
            }
            controls(row)
          }
        }
        if offset > 0 { Button("上一页") { offset -= 50 } }
        if more { Button("下一页") { offset += 50 } }
      }.navigationTitle("下载")
        .searchable(text: $search, prompt: "搜索本机副本")
        .toolbar { if !embedded { Button("完成") { dismiss() } } }
        .onChange(of: search) { offset = 0 }
        .task(id: [search, String(offset), String(store.revision)]) {
          do {
            let page = try store.rows(
              client.address, search: search, offset: offset, lookAhead: true)
            let result = Self.visiblePage(page, at: offset)
            if result.offset != offset {
              offset = result.offset
              return
            }
            rows = result.rows
            more = result.more
          } catch {
            store.message = "无法读取本机下载"
          }
        }
        .confirmationDialog(
          "只移除本机文件，NAS 原片保持不变。",
          isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
          presenting: removing
        ) { row in
          Button("移除本地副本", role: .destructive) { removeCopy(row) }
        }
    }.frame(minWidth: 300, minHeight: 400)
  }

  struct Page {
    let rows: [OfflineCopy]
    let more: Bool
    let offset: Int
  }

  static func visiblePage(_ page: [OfflineCopy], at offset: Int) -> Page {
    let start = page.isEmpty ? max(0, offset - 50) : offset
    return Page(rows: Array(page.prefix(50)), more: page.count > 50, offset: start)
  }

  func removeCopy(_ row: OfflineCopy) {
    do { try store.remove(row) } catch { store.message = "请停止播放或暂停下载后再移除" }
  }

  func queue(for clip: Clip, from rows: [OfflineCopy]) -> [Clip] {
    guard !clip.series.isEmpty else { return [clip] }
    return rows.compactMap { copy -> Clip? in
      guard let item = copy.clip, item.libraryID == clip.libraryID,
        item.series == clip.series, item.workKey == clip.workKey, store.localFile(copy) != nil
      else { return nil }
      return item
    }.sorted { lhs, rhs in
      let left = (Int(lhs.season) ?? 0, Int(lhs.episode) ?? 0)
      let right = (Int(rhs.season) ?? 0, Int(rhs.episode) ?? 0)
      return left < right
    }
  }

  private func controls(_ row: OfflineCopy) -> some View {
    HStack {
      Text(ByteCountFormatter.string(fromByteCount: row.received, countStyle: .file)).font(.caption)
      if store.active == row.key {
        Text(
          ByteCountFormatter.string(fromByteCount: Int64(store.bytesPerSecond), countStyle: .file)
            + "/s"
        ).font(.caption)
      } else if row.queued {
        Text("排队中").font(.caption)
      }
      Spacer()
      if row.queued {
        Button("暂停") { store.pause(row) }
      } else if let clip = row.clip, store.localFile(row) == nil {
        Button("继续") { store.enqueue([clip], server: client.address) }
      }
      Button(row.ready ? "移除" : "取消", role: .destructive) { removing = row }
        .disabled(store.active == row.key)
    }.buttonStyle(.borderless)
  }
}
