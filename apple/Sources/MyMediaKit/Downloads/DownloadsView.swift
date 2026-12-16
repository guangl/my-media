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
    Group {
      #if os(macOS)
        desktopSelection(preferred, chosen: chosen)
      #else
        NavigationStack {
          List {
            Section {
              scopePicker
              if scope != .custom { versionPicker }
            } header: {
              Text(clip.display)
            } footer: {
              Text("自动附带可用字幕、海报和作品资料")
              if scope == .season || scope == .series {
                Text("其他集各选一个可播放的原文件，可用自选文件逐项调整。")
              }
            }
            if scope == .custom {
              customRows
            }
            Section {
              LabeledContent("已选择", value: "\(chosen.count) 个视频")
              if chosen.count == 1, let file = files.first(where: { $0.id == chosen.first?.id }) {
                Text(file.summary).font(.caption).foregroundStyle(.secondary)
              }
              storage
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
      #endif
    }
    .onChange(of: scope) { old, new in
      if new == .custom {
        selected = Set(selection(for: old, preferred: preferred, custom: selected).map(\.id))
      }
    }
    .task { await readVersions() }
    #if os(iOS)
      .frame(minWidth: 300, minHeight: 360)
      .presentationDetents([.medium, .large])
    #endif
  }
  #if os(macOS)
    private func desktopSelection(_ preferred: Clip, chosen: [Clip]) -> some View {
      let episodic = !clip.episode.isEmpty
      let seasons = Set(rows.map(\.season))
      let distinctEpisodes = Self.versions(rows, preferred: preferred).count
      let file = files.first { $0.id == preferred.id }
      return VStack(alignment: .leading, spacing: 20) {
        HStack(alignment: .top, spacing: 18) {
          if let client {
            PosterCover(client: client, clip: clip).frame(width: 86)
          }
          VStack(alignment: .leading, spacing: 8) {
            Label("下载到 Mac", systemImage: "arrow.down.circle").font(.subheadline.weight(.medium))
              .foregroundStyle(.secondary)
            Text(clip.series.isEmpty ? clip.title : clip.series)
              .font(.title2.bold()).lineLimit(3).fixedSize(horizontal: false, vertical: true)
            if episodic {
              Text(episodeName(clip)).font(.body.weight(.medium))
            }
            if let file, scope == .current {
              Text(file.summary).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
            }
          }.frame(maxWidth: .infinity, alignment: .leading)
        }
        if rows.count > 1 {
          VStack(alignment: .leading, spacing: 9) {
            Text("下载范围").font(.headline)
            Picker("下载范围", selection: $scope) {
              Text(episodic ? "当前集" : "当前电影").tag(Scope.current)
              if episodic && distinctEpisodes > 1 {
                Text("本季").tag(Scope.season)
                if seasons.count > 1 { Text("全剧").tag(Scope.series) }
              }
              Text("自选").tag(Scope.custom)
            }.labelsHidden().pickerStyle(.segmented).controlSize(.large)
            if scope == .custom {
              ScrollView {
                LazyVStack(spacing: 0) {
                  ForEach(rows, id: \.id) { item in
                    Toggle(
                      isOn: Binding(
                        get: { selected.contains(item.id) },
                        set: { enabled in
                          if enabled { selected.insert(item.id) } else { selected.remove(item.id) }
                        })
                    ) {
                      HStack {
                        if !item.episode.isEmpty { Text(episodeName(item)).fixedSize() }
                        Text(URL(fileURLWithPath: item.path).lastPathComponent)
                          .lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                        Spacer(minLength: 0)
                      }
                    }.toggleStyle(.checkbox).padding(.vertical, 8)
                  }
                }.padding(.horizontal, 10)
              }.frame(height: min(165, CGFloat(rows.count) * 36))
                .background(.primary.opacity(0.045), in: .rect(cornerRadius: 10))
            } else if choices.count > 1 {
              versionPicker
            }
          }
        }
        VStack(alignment: .leading, spacing: 7) {
          HStack {
            Text("已选 \(chosen.count) 项").font(.headline)
            Spacer()
            storage.fixedSize().foregroundStyle(.secondary)
          }
          Text("自动附带可用的字幕、海报和作品资料。").font(.subheadline).foregroundStyle(.secondary)
        }
        HStack(spacing: 12) {
          Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
          Button {
            dismiss()
            submit(chosen)
          } label: {
            Label("开始下载", systemImage: "arrow.down.circle.fill").font(.headline).frame(
              maxWidth: .infinity)
          }.buttonStyle(.borderedProminent).disabled(chosen.isEmpty)
        }.controlSize(.extraLarge)
      }.padding(24).frame(width: 470).fixedSize(horizontal: false, vertical: true).mediaPanelTheme()
    }

    private func episodeName(_ item: Clip) -> String {
      item.season.isEmpty ? "第 \(item.episode) 集" : "第 \(item.season) 季 · 第 \(item.episode) 集"
    }
  #endif

  private var scopePicker: some View {
    Picker("范围", selection: $scope) {
      Text(clip.episode.isEmpty ? "当前电影" : "当前集").tag(Scope.current)
      if !clip.episode.isEmpty && !episodes.isEmpty {
        Text("整季").tag(Scope.season)
        Text("整部作品").tag(Scope.series)
      }
      if rows.count > 1 { Text("自选文件").tag(Scope.custom) }
    }
  }
  private var versionPicker: some View {
    Picker(scope == .current ? "版本" : "当前集版本", selection: $version) {
      ForEach(choices, id: \.id) { row in
        Text(URL(fileURLWithPath: row.path).lastPathComponent).tag(row.id)
      }
    }
  }
  private var customRows: some View {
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
  @ViewBuilder private var storage: some View {
    if let bytes = DownloadStore.shared?.available {
      LabeledContent(
        "本机可用", value: ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file))
    }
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
  @State private var batchCopy: OfflineCopy?
  @State private var removing: OfflineCopy?
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      Group {
        #if os(macOS)
          desktop
        #else
          List {

            if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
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
                        Text(row.watched ? "已看" : "本地播放 · " + clockText(row.position)).font(
                          .caption)
                        Text(clip.summary).lineLimit(2).font(.caption)
                      }
                    }.id(file)
                  }
                } else {
                  HStack {
                    Text(row.title).font(.headline).lineLimit(2)
                    Spacer()
                    if row.size > 0 {
                      Text(
                        (Double(row.received) / Double(row.size)).formatted(
                          .percent.precision(.fractionLength(0)))
                      )
                      .monospacedDigit().foregroundStyle(.secondary)
                    }
                  }
                  if row.size > 0 {
                    ProgressView(value: Double(row.received), total: Double(row.size))
                  }
                  if !row.problem.isEmpty {
                    Text(row.problem).font(.caption).foregroundStyle(.secondary)
                  }
                }

                if let clip = row.clip, store.localFile(row) != nil {
                  OfflineMarkButton(client: client, clip: clip, copy: row)
                }
                controls(row)
              }.padding(.vertical, 8).help(
                row.clip.map { URL(fileURLWithPath: $0.path).lastPathComponent } ?? row.title)
            }
            if offset > 0 { Button("上一页") { offset -= 50 } }
            if more { Button("下一页") { offset += 50 } }
          }
          .navigationTitle("下载")
          .searchable(text: $search, prompt: "搜索本机副本")
          .toolbar { if !embedded { Button("完成") { dismiss() } } }
        #endif
      }
      .overlay {
        if rows.isEmpty && store.message.isEmpty {
          if search.isEmpty {
            ContentUnavailableView(
              "暂无下载", systemImage: "arrow.down.circle",
              description: Text("在影片详情页点下载，即可在这里离线观看。"))
          } else {
            ContentUnavailableView.search(text: search)
          }
        }
      }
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
    }
    #if os(macOS)
      .frame(width: embedded ? nil : 540, height: embedded ? nil : 420)
      .mediaPanelTheme()
    #else
      .frame(minWidth: 300, minHeight: 400)
    #endif
  }

  #if os(macOS)
    @ViewBuilder private var desktop: some View {
      if embedded {
        downloadContent.navigationTitle("下载")
          .searchable(text: $search, placement: .toolbar, prompt: "搜索下载")
      } else {
        VStack(spacing: 0) {
          HStack(spacing: 12) {
            Button("关闭", systemImage: "xmark") { dismiss() }.labelStyle(.iconOnly)
              .buttonStyle(.plain).keyboardShortcut(.cancelAction).help("关闭")
            Text("下载").font(.title2.bold())
            Spacer()
            HStack {
              Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
              TextField("搜索下载", text: $search).textFieldStyle(.plain)
            }.padding(8).frame(width: 180).background(
              .primary.opacity(0.06), in: .rect(cornerRadius: 8))
          }.padding(16)
          Divider()
          downloadContent
        }
      }
    }

    private var downloadContent: some View {
      let available = rows.filter { $0.clip != nil && store.localFile($0) != nil }
      let keys = Set(available.map(\.key))
      let pending = rows.filter { !keys.contains($0.key) }
      return ScrollView {
        LazyVStack(alignment: .leading, spacing: 18) {
          if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
          if !pending.isEmpty {
            Text("下载任务").font(.title2.bold())
            ForEach(pending, id: \.key) { row in
              VStack(alignment: .leading, spacing: 9) {
                HStack {
                  Text(row.title).font(.headline).lineLimit(2)
                  Spacer()
                  if row.size > 0 {
                    Text(
                      (Double(row.received) / Double(row.size)).formatted(
                        .percent.precision(.fractionLength(0)))
                    )
                    .monospacedDigit()
                  }
                }
                if row.size > 0 {
                  ProgressView(value: Double(row.received), total: Double(row.size))
                }
                if !row.problem.isEmpty {
                  Text(row.problem).foregroundStyle(.secondary)
                } else if !row.queued && store.active != row.key {
                  Text(row.ready ? "本机文件不可用" : "已暂停").foregroundStyle(.secondary)
                }
                controls(row)
              }.padding(16).background(.primary.opacity(0.05), in: .rect(cornerRadius: 14))
            }
          }
          if !available.isEmpty {
            Text("已下载").font(.title2.bold())
            LazyVGrid(
              columns: [
                GridItem(.adaptive(minimum: embedded ? 158 : 145), spacing: 18, alignment: .top)
              ], spacing: 22
            ) {
              ForEach(available, id: \.key) { row in
                if let clip = row.clip { downloadTile(row, clip: clip) }
              }
            }
          }
          HStack {
            if offset > 0 { Button("上一页") { offset -= 50 } }
            Spacer()
            if more { Button("下一页") { offset += 50 } }
          }
        }.padding(embedded ? 24 : 16)
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func downloadTile(_ row: OfflineCopy, clip: Clip) -> some View {
      VStack(alignment: .leading, spacing: 7) {
        NavigationLink {
          PlayerScreen(
            client: client, clip: clip, episodes: queue(for: clip, from: rows), mode: "auto",
            exactVersion: true)
        } label: {
          Rectangle().fill(.primary.opacity(0.06)).aspectRatio(2.0 / 3, contentMode: .fit)
            .overlay {
              if let data = row.poster,
                let image = CGImageSourceCreateWithData(data as CFData, nil),
                let poster = CGImageSourceCreateThumbnailAtIndex(
                  image, 0,
                  [
                    kCGImageSourceCreateThumbnailFromImageAlways: true,
                    kCGImageSourceThumbnailMaxPixelSize: 720,
                  ] as CFDictionary)
              {
                Image(decorative: poster, scale: 1).resizable().scaledToFill()
              } else {
                Image(systemName: "film").font(.largeTitle).foregroundStyle(.secondary)
              }
            }.clipped()
            .overlay(alignment: .bottomLeading) {
              HStack(spacing: 6) {
                Image(systemName: row.watched ? "checkmark" : "play.fill")
                Text(row.watched ? "已看" : row.position > 0 ? clockText(row.position) : "播放")
              }.font(.caption.bold()).foregroundStyle(.white).padding(.horizontal, 9).padding(
                .vertical, 6
              )
              .background(.black.opacity(0.7), in: Capsule()).padding(9)
            }.clipShape(.rect(cornerRadius: 12))
        }.buttonStyle(.plain).accessibilityLabel("播放 " + row.title).help(row.title)
        HStack(alignment: .top, spacing: 4) {
          VStack(alignment: .leading, spacing: 4) {
            Text(clip.series.isEmpty ? row.title : clip.series).font(.headline).lineLimit(2)
            Text(row.downloadCaption).font(.subheadline).foregroundStyle(.secondary)
          }.frame(maxWidth: .infinity, alignment: .leading)
          Menu {
            OfflineMarkButton(
              client: client, clip: clip, copy: row, batchAction: { batchCopy = row })
            Divider()
            Button("移除本地副本", systemImage: "trash", role: .destructive) { removing = row }
              .disabled(store.active == row.key)
          } label: {
            Label("更多操作", systemImage: "ellipsis.circle").labelStyle(.iconOnly)
          }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("更多操作")
        }
      }.sheet(
        isPresented: Binding(
          get: { batchCopy?.key == row.key }, set: { if !$0 { batchCopy = nil } })
      ) {
        BatchMarks(client: client, clip: clip).mediaPanelTheme()
      }
    }
  #endif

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

extension OfflineCopy {
  var downloadCaption: String {
    let bytes = ByteCountFormatter.string(fromByteCount: received, countStyle: .file)
    guard let clip, !clip.episode.isEmpty, !clip.series.isEmpty else { return bytes }
    let episode = clip.season.isEmpty ? "第 \(clip.episode) 集" : "S\(clip.season) E\(clip.episode)"
    return episode + " · " + bytes
  }
}
