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
    @ViewBuilder private func desktopScope(_ preferred: Clip) -> some View {
      let episodic = !clip.episode.isEmpty
      let seasons = Set(rows.map(\.season))
      let distinctEpisodes = Self.versions(rows, preferred: preferred).count
      if rows.count > 1 {
        VStack(alignment: .leading, spacing: 9) {
          HStack(spacing: 4) {
            scopeButton(episodic ? "当前集" : "当前电影", .current)
            if episodic && distinctEpisodes > 1 {
              scopeButton("本季", .season)
              if seasons.count > 1 || (client != nil && complete == nil) {
                scopeButton("全剧", .series)
              }
            }
            scopeButton("自选", .custom)
          }
          .padding(4).background(.primary.opacity(0.06), in: .rect(cornerRadius: 12))
          .accessibilityElement(children: .contain).accessibilityLabel("下载范围")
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

    }
    private func scopeButton(_ title: String, _ value: Scope) -> some View {
      Button {
        scope = value
      } label: {
        Text(title).font(.body.weight(.medium))
          .foregroundStyle(scope == value ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
          .frame(maxWidth: .infinity, minHeight: 30)
          .background(.tint.opacity(scope == value ? 0.14 : 0), in: .rect(cornerRadius: 9))
          .contentShape(Rectangle())
      }.buttonStyle(MediaCardButtonStyle()).accessibilityAddTraits(
        scope == value ? .isSelected : [])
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

    private func episodeName(_ item: Clip) -> String {
      item.season.isEmpty ? "第 \(item.episode) 集" : "第 \(item.season) 季 · 第 \(item.episode) 集"
    }
  #endif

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
