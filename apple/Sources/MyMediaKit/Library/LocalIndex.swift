import MyMediaAPI
import MyMediaUI
import SwiftUI

struct LocalIndex: View {
  let client: PlaybackClient
  let library: String
  let item: Clip
  let kind: String
  var related: [Clip] = []
  @State var units: [Mymedia_V1_ContentUnit] = []
  @State var total = 0
  @State private var loading = false
  @State private var failed = false
  @State private var enabled: Bool?
  @State private var progress: LocalProgressSync?
  @State private var launch: LocalMediaLaunch?
  @State private var refresh = 0
  @Environment(\.scenePhase) private var phase

  private var music: Bool { kind == "music" }
  private var comic: Bool { kind == "comic" }
  private var canOpen: Bool { enabled == true && total > 0 && item.state == "indexed" }
  private var resume: LocalMediaPosition? {
    guard let progress, progress.dirty || progress.current.version > 0,
      (0..<total).contains(progress.current.index)
    else { return nil }
    return progress.current.position
  }

  var body: some View {
    List {
      Section {
        Label(item.technicalSummary, systemImage: LocalMediaIcon.symbol(kind))
        if !item.summary.isEmpty { Text(item.summary) }
        if canOpen {
          actions
        } else if enabled == false {
          Text("此服务仅提供目录。请在服务端启用音乐与阅读。").foregroundStyle(.secondary)
        } else if item.state != "indexed" {
          Text("文件暂不可用，请检查扫描状态。").foregroundStyle(.secondary)
        }
        if let warning = progress?.warning { Text(warning).font(.caption) }
      }
      Section(music ? "曲目" : comic ? "页面" : "目录") {
        ForEach(units.indices, id: \.self) { index in
          if canOpen {
            Button {
              open(index)
            } label: {
              row(index)
            }.buttonStyle(MediaCardButtonStyle())
          } else {
            row(index)
          }
        }
        if loading {
          MediaLoading()
        } else if failed {
          MediaRetry("读取失败，重试") { refresh += 1 }
        } else if units.count < total {
          Button("加载更多") { Task { await load(more: true) } }.buttonStyle(MediaButtonStyle(.inline))
        }
      }
    }
    .mediaDestination().navigationTitle(item.title)
    .task(id: refresh) { await load() }
    .toolbar {
      Button("刷新进度", systemImage: "arrow.clockwise") { refresh += 1 }.disabled(loading)
    }
    .onChange(of: phase) {
      if phase == .active && launch == nil { refresh += 1 }
    }
    #if os(iOS)
      .fullScreenCover(item: $launch, onDismiss: afterClose) { viewer($0) }
    #else
      .mediaSheet(item: $launch, onDismiss: afterClose) { viewer($0) }
    #endif
  }

  @ViewBuilder private var actions: some View {
    if let resume {
      Button {
        launch = LocalMediaLaunch(files: [item], start: nil)
      } label: {
        Label(
          (music ? "继续收听" : "继续阅读") + " · " + location(resume),
          systemImage: music ? "play.fill" : "bookmark.fill")
      }.buttonStyle(MediaButtonStyle(.primary))
    }
    Button(music ? "从头播放" : "开始阅读", systemImage: music ? "play.fill" : "book") {
      open(0)
    }.buttonStyle(MediaButtonStyle(resume == nil ? .primary : .secondary))
    if music {
      let files = LocalMediaLaunch.queue(from: item, library: library, items: related)
      if files.count > 1 {
        Button("从此文件开始连播（\(files.count) 个文件）", systemImage: "music.note.list") {
          launch = LocalMediaLaunch(files: files, start: LocalMediaPosition())
        }.buttonStyle(MediaButtonStyle())
      }
    }
  }

  private func location(_ position: LocalMediaPosition) -> String {
    let number = position.index + 1
    if music { return "第 \(number) 首 · " + clockText(Double(position.positionMs) / 1000) }
    if comic { return "第 \(number) 页" }
    return "第 \(number) 节 · \(Int((position.fraction * 100).rounded()))%"
  }

  private func row(_ index: Int) -> some View {
    let unit = units[index]
    return HStack(spacing: 12) {
      Text("\(index + 1)").monospacedDigit().foregroundStyle(.secondary)
      VStack(alignment: .leading) {
        Text(unit.group.isEmpty ? unit.title : unit.group + " · " + unit.title)
        if music {
          Text(clockText(Double(unit.startMs) / 1000)).font(.caption)
        } else if unit.line > 0 {
          Text("第 \(unit.line) 行").font(.caption)
        }
      }
      Spacer()
      if resume?.index == index {
        Image(systemName: "bookmark.fill").foregroundStyle(.tint).accessibilityLabel("上次位置")
      } else if canOpen {
        Image(systemName: music ? "play" : "chevron.right").foregroundStyle(.secondary)
      }
    }.contentShape(Rectangle())
  }

  private func viewer(_ selection: LocalMediaLaunch) -> some View {
    LocalMediaViewer(
      address: client.address, library: library, kind: kind, launch: selection,
      lastKnown: progress?.current)
  }

  private func open(_ index: Int) {
    launch = LocalMediaLaunch(files: [item], start: LocalMediaPosition(index: index))
  }

  private func afterClose() { refresh += 1 }

  private func load(more: Bool = false) async {
    loading = true
    defer { loading = false }
    do {
      if units.isEmpty || more && units.count < total {
        let data = try await LocalMediaDirectory(units: units, total: total).next(
          CatalogClient(client.address), library: library, id: item.id)
        units = data.units
        total = data.total
      }
      let local = try LocalMediaClient(address: client.address, item: item)
      do {
        enabled = try await local.enabled()
      } catch LocalMediaError.unavailable {
        enabled = false
      }
      if enabled == true && item.state == "indexed" {
        let session = LocalProgressJournal.shared.session(local)
        try await session.refresh(fallback: progress?.current)
        progress = session
      }
      failed = false
    } catch {
      if !Task.isCancelled { failed = true }
    }
  }
}

enum LocalMediaIcon {
  static func sidebar(_ kind: String) -> String {
    symbol(kind, fallback: kind == "movie" ? "film" : "tv")
  }

  static func symbol(_ kind: String, fallback: String = "film") -> String {
    switch kind {
    case "music": "music.note"
    case "novel": "book.closed"
    case "comic": "rectangle.stack"
    default: fallback
    }
  }
}
