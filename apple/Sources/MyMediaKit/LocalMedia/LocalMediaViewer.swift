import MyMediaAPI
import MyMediaUI
import SwiftUI

@MainActor
struct LocalMediaContext {
  let item: Clip
  let units: [Mymedia_V1_ContentUnit]
  let total: Int
  let start: LocalMediaPosition
  let audioURL: URL
  let page: @Sendable (Int) async throws -> Data
  let chapter: @Sendable (Int) async throws -> String
  let report: (LocalMediaPosition) -> Void
  let autoPlay: Bool
  let previousFile: (() -> Void)?
  let nextFile: (() -> Void)?
}

struct LocalMediaLaunch: Identifiable {
  let id = UUID()
  let files: [Clip]
  let start: LocalMediaPosition?

  static func queue(from item: Clip, library: String, items: [Clip]) -> [Clip] {
    var ids: Set<String> = [item.id]
    let start = items.firstIndex { $0.id == item.id } ?? 0
    var files = [item]
    for candidate in items[start...] + items[..<start] {
      guard candidate.libraryID.isEmpty || candidate.libraryID == library,
        candidate.libraryKind.isEmpty || candidate.libraryKind == "music",
        candidate.state == "indexed", ids.insert(candidate.id).inserted
      else { continue }
      files.append(candidate)
      if files.count == 100 { break }
    }
    return files
  }
}

struct LocalMediaViewer: View {
  let address: String
  let library: String
  let kind: String
  let launch: LocalMediaLaunch
  var lastKnown: LocalMediaProgress?
  @Environment(\.dismiss) private var dismiss
  @State private var file = 0
  @State private var first = true
  @State private var useLatest = false
  @State private var reload = UUID()
  @State private var context: LocalMediaContext?
  @State private var progress: LocalProgressSync?
  @State private var failed = false

  private var item: Clip { launch.files[file] }

  var body: some View {
    NavigationStack {
      VStack(spacing: 0) {
        if let warning = progress?.warning {
          HStack {
            Text(warning).font(.caption)
            if progress?.blocked == true || progress?.dirty == false {
              Button("重新打开") { select(file, resume: true) }
                .buttonStyle(MediaButtonStyle(.inline))
            } else {
              Button("重试") { Task { await progress?.flush() } }
                .buttonStyle(MediaButtonStyle(.inline))
            }
          }.padding(8)
        }
        if let context {
          switch kind {
          case "music": LocalMusicPlayer(context: context)
          case "comic": LocalComicReader(context: context)
          default: LocalNovelReader(context: context)
          }
        } else if failed {
          MediaRetry("无法打开文件，请检查网络与媒体库后重试") { reload = UUID() }
        } else {
          MediaLoading()
        }
      }
      .id(reload)
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .navigationTitle(item.title)
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("关闭", systemImage: "xmark") { dismiss() }
        }
        if launch.files.count > 1 {
          ToolbarItem(placement: .primaryAction) {
            Menu("播放队列", systemImage: "music.note.list") {
              ForEach(launch.files.indices, id: \.self) { index in
                Button {
                  select(index)
                } label: {
                  if index == file {
                    Label(launch.files[index].title, systemImage: "checkmark")
                  } else {
                    Text(launch.files[index].title)
                  }
                }
              }
            }
          }
        }
      }
    }
    #if os(macOS)
      .frame(minWidth: 540, idealWidth: 810, minHeight: 480, idealHeight: 680)
    #endif
    .task(id: reload) { await open() }
  }

  private func select(_ index: Int, resume: Bool = false) {
    context = nil
    progress = nil
    file = index
    first = false
    useLatest = resume
    reload = UUID()
  }

  private func open() async {
    failed = false
    let index = file
    let target = item
    let request = reload
    do {
      let client = try LocalMediaClient(address: address, item: target)
      let session = LocalProgressJournal.shared.session(client)
      async let directory = LocalMediaDirectory.load(
        CatalogClient(address), library: library, item: target, comic: kind == "comic")
      try await session.refresh(fallback: index == 0 ? lastKnown : nil)
      let info = try await directory
      guard !Task.isCancelled, request == reload else { return }
      let start = first ? launch.start : (useLatest ? nil : LocalMediaPosition())
      let selected = start ?? session.current.position
      guard (0..<info.total).contains(selected.index) else { throw LocalMediaError.unavailable }
      progress = session
      context = LocalMediaContext(
        item: target, units: info.units, total: info.total, start: selected,
        audioURL: client.audioURL, page: client.page, chapter: client.chapter,
        report: session.report, autoPlay: kind == "music",
        previousFile: index > 0 ? { select(index - 1) } : nil,
        nextFile: index + 1 < launch.files.count ? { select(index + 1) } : nil)
    } catch {
      if !Task.isCancelled && request == reload { failed = true }
    }
  }
}
