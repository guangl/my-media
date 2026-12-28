import ImageIO
import MyMediaUI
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
      .mediaSheet(
        isPresented: $flow.selecting,
        onDismiss: { flow.closeSelection() },
        content: {
          DownloadSelection(clip: clip, episodes: episodes, client: client) { selected in
            flow.submit(selected) { store.enqueue($0, server: client.address) }
          }
        }
      )
      .mediaSheet(isPresented: $flow.managing) { DownloadsView(client: client, store: store) }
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
  @State private var complete: [Clip]?
  @State private var batchFailed = false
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
    return ([clip] + (complete ?? episodes) + alternatives).filter {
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
    let needsBatch = scope != .current && clip.supportsEpisodes && client != nil
    let chosen =
      needsBatch && complete == nil
      ? [] : selection(for: scope, preferred: preferred, custom: selected)
    Group {
      #if os(macOS)
        desktopSelection(preferred, chosen: chosen)
      #else
        compactSelection(chosen)
      #endif
    }
    .onChange(of: scope) { old, new in
      if new == .custom {
        selected = Set(selection(for: old, preferred: preferred, custom: selected).map(\.id))
      }
    }
    .task { await readVersions() }
    .task(id: needsBatch) {
      guard needsBatch, complete == nil, let client else { return }
      batchFailed = false
      do {
        complete = try await EpisodeSection.load(
          client: client, library: clip.libraryID, clip: clip, compact: true
        ).rows
      } catch { if !Task.isCancelled { batchFailed = true } }
    }
    .safeAreaInset(edge: .bottom) {
      if needsBatch && complete == nil {
        if batchFailed {
          MediaInlineState("加载失败，请重新选择下载范围", icon: "exclamationmark.circle")
        } else {
          MediaLoading("正在读取完整集数")
        }
      }
    }
    #if os(iOS)
      .frame(minWidth: 300, minHeight: 360)
      .presentationDetents([.medium, .large])
    #endif
  }
}

extension DownloadSelection {
  #if os(macOS)
    private func scopeOptions(_ preferred: Clip) -> [(Scope, String)] {
      let episodic = !clip.episode.isEmpty
      var options: [(Scope, String)] = [(.current, episodic ? "当前集" : "当前电影")]
      if episodic && Self.versions(rows, preferred: preferred).count > 1 {
        options.append((.season, "本季"))
        if Set(rows.map(\.season)).count > 1 || (client != nil && complete == nil) {
          options.append((.series, "全剧"))
        }
      }
      options.append((.custom, "自选"))
      return options
    }

    @ViewBuilder private func desktopScope(_ preferred: Clip) -> some View {
      if rows.count > 1 {
        VStack(alignment: .leading, spacing: 9) {
          MediaChoiceGroup("下载范围", selection: $scope, options: scopeOptions(preferred))
          if scope == .custom {
            customRows
          } else if choices.count > 1 {
            versionPicker
          }
        }
      }
    }

    private func desktopSelection(_ preferred: Clip, chosen: [Clip]) -> some View {
      let file = files.first { $0.id == preferred.id }
      return VStack(alignment: .leading, spacing: 16) {
        HStack(spacing: 16) {
          if let client {
            PosterCover(client: client, clip: clip).frame(width: 64, height: 96)
          }
          VStack(alignment: .leading, spacing: 6) {
            Label("下载到 Mac", systemImage: "arrow.down.circle")
              .font(.subheadline.weight(.medium)).foregroundStyle(.tint)
            MediaHeading(clip.series.isEmpty ? clip.title : clip.series).lineLimit(2)
            if !clip.episode.isEmpty {
              Text(episodeName(clip)).foregroundStyle(.secondary)
            }
            if let file, scope == .current {
              Text(file.summary).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
          }.frame(maxWidth: .infinity, alignment: .leading)
        }
        desktopScope(preferred)
        VStack(alignment: .leading, spacing: 6) {
          HStack {
            Text("已选 \(chosen.count) 项").font(.headline).monospacedDigit()
            Spacer()
            storage.fixedSize().foregroundStyle(.secondary)
          }
          Text("包含可用的字幕、海报和作品资料").font(.subheadline).foregroundStyle(.secondary)
        }
        Divider()
        HStack(spacing: 10) {
          Spacer()
          Button("取消") { dismiss() }.buttonStyle(MediaButtonStyle()).keyboardShortcut(.cancelAction)
          Button {
            dismiss()
            submit(chosen)
          } label: {
            Label("开始下载", systemImage: "arrow.down.to.line").padding(.horizontal, 6)
          }.buttonStyle(MediaButtonStyle(.primary)).keyboardShortcut(.defaultAction)
            .disabled(chosen.isEmpty)
        }.controlSize(.large)
      }
      .padding(22)
      .frame(minWidth: 360, idealWidth: 440, maxWidth: 560)
      .fixedSize(horizontal: false, vertical: true)
      .presentationSizing(.fitted)
      .mediaPanelTheme()
    }

  #endif

  private func episodeName(_ item: Clip) -> String {
    item.season.isEmpty ? "第 \(item.episode) 集" : "第 \(item.season) 季 · 第 \(item.episode) 集"
  }

  func compactSelection(_ chosen: [Clip]) -> some View {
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
        }.buttonStyle(MediaButtonStyle(.primary)).disabled(chosen.isEmpty).padding()
      }
    }
  }
  private var scopePicker: some View {
    MediaSettingRow("范围") {
      MediaFilterChips("范围", selection: $scope, options: compactScopes)
    }
  }

  var compactScopes: [MediaOption<Scope>] {
    var options = [MediaOption(Scope.current, clip.episode.isEmpty ? "当前电影" : "当前集")]
    if !clip.episode.isEmpty && !episodes.isEmpty {
      options.append(.init(.season, "整季"))
      options.append(.init(.series, "整部作品"))
    }
    if rows.count > 1 { options.append(.init(.custom, "自选文件")) }
    return options
  }

  private var versionPicker: some View {
    Picker(scope == .current ? "版本" : "当前集版本", selection: $version) {
      ForEach(choices, id: \.id) { row in
        Text(URL(fileURLWithPath: row.path).lastPathComponent).tag(row.id)
      }
    }
  }
  var fileOptions: [MediaOption<String>] {
    rows.map { item in
      let name = URL(fileURLWithPath: item.path).lastPathComponent
      let prefix = item.episode.isEmpty ? "" : episodeName(item) + " · "
      return MediaOption(item.id, prefix + name)
    }
  }

  @ViewBuilder private var customRows: some View {
    let files = fileOptions
    // A longer list would push the download action out of a compact panel.
    if files.count > 4 {
      MediaMultiChoice("选择文件", selection: $selected, options: files)
    } else {
      ForEach(files) { file in
        Toggle(isOn: $selected.mediaChecked([file.value])) {
          Text(file.title).lineLimit(2).truncationMode(.middle)
            .frame(maxWidth: .infinity, alignment: .leading)
        }.toggleStyle(MediaCheckboxStyle()).help(file.title)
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
