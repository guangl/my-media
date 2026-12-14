import SwiftUI

typealias VideoMark = Mymedia_V1_Bookmark

struct SegmentLoop {
  private(set) var start: Double?
  private(set) var end: Double?

  mutating func begin(_ seconds: Double) {
    guard seconds.isFinite, seconds >= 0 else { return }
    start = seconds
    end = nil
  }

  mutating func finish(_ seconds: Double) {
    guard let start, seconds.isFinite, seconds >= start + 0.5 else { return }
    end = seconds
  }

  func rewind(at position: Double, ended: Bool) -> Double? {
    guard let end, ended || position >= end else { return nil }
    return start
  }
}

@Observable @MainActor
final class BookmarkStore {
  var rows: [VideoMark] = []
  var next = ""
  var error = ""
  var saving = false
  var pending: [WatchRequest] = []
  private var generation = 0

  func load(_ client: PlaybackClient, item: String = "", after: String = "") async {
    pending = BookmarkJournal.shared.changes(client.address, item: item)
    generation += 1
    let token = generation
    do {
      let result = try await client.records("bookmarks", item: item, after: after)
      guard token == generation, !Task.isCancelled else { return }
      rows = after.isEmpty ? result.bookmarks : rows + result.bookmarks
      next = result.next
      error = ""
    } catch {
      if token == generation && !Task.isCancelled { self.error = "无法读取书签，请检查连接。" }
    }
  }

  func save(_ mark: VideoMark, client: PlaybackClient, item: String, remove: Bool = false) async {
    guard !saving else { return }
    saving = true
    defer { saving = false }
    var request = WatchRequest()
    request.action = remove ? "deleteBookmark" : "saveBookmark"
    request.bookmark = mark
    do {
      let journal = BookmarkJournal.shared
      try journal.record(request, address: client.address)
      await journal.flush(client)
      await load(client, item: item)
      if pending.contains(where: { $0.bookmark.id == mark.id }) {
        error = "已保存在本机，等待同步。可在所有书签中检查。"
      }
    } catch {
      self.error = "书签未保存。请检查连接或刷新后重试。"
    }
  }
}

extension PlayerScreen {
  func addBookmark(_ model: PlayerModel) {
    var mark = VideoMark()
    mark.id = UUID().uuidString
    mark.itemID = clip.id
    mark.title = clip.display
    mark.start = model.loop.end == nil ? model.current : model.loop.start ?? model.current
    mark.end = model.loop.end ?? 0
    let item = clip.id
    Task { await model.marks.save(mark, client: client, item: item) }
  }

  var bookmarkOptions: some View {
    Section("书签与片段") {
      let model = player
      let store = model.marks
      let item = clip.id
      HStack {
        Button("设为 A 点") { model.loop.begin(model.current) }
        Button("设为 B 点") {
          model.loop.finish(model.current)
          model.endPreload()
          if let start = model.loop.start { model.seek(start) }
        }.disabled(model.loop.start.map { model.current < $0 + 0.5 } ?? true)
        Button("清除") { model.loop = SegmentLoop() }.disabled(model.loop.start == nil)
      }.buttonStyle(.borderless)
      if let start = model.loop.start {
        Text("A " + clockText(start) + "　B " + (model.loop.end.map(clockText) ?? "待设置"))
          .monospacedDigit()
      }
      Button(model.loop.end == nil ? "添加当前位置" : "保存循环片段") {
        addBookmark(model)
      }.disabled(store.saving)
      if !store.pending.isEmpty { Text("本机待同步 · \(store.pending.count)") }
      if !store.error.isEmpty { Text(store.error).foregroundStyle(.red) }
      ForEach(store.rows, id: \.id) { mark in
        HStack {
          if let info = model.info, let url = try? client.mediaURL(info) {
            AsyncImage(
              url: url.deletingLastPathComponent().appending(
                path: "mark-\(FrameCapture.milliseconds(mark.start)).jpg")
            ) { image in
              image.resizable().scaledToFit()
            } placeholder: {
              Image(systemName: "film")
            }.frame(width: 72, height: 46)
          }
          Button {
            model.loop = SegmentLoop()
            if mark.end > mark.start {
              model.loop.begin(mark.start)
              model.loop.finish(mark.end)
            }
            model.seek(mark.start)
            model.pause(false)
            settings = false
          } label: {
            VStack(alignment: .leading) {
              Text(mark.name.isEmpty ? clockText(mark.start) : mark.name)
              if mark.end > 0 { Text(clockText(mark.start) + " – " + clockText(mark.end)) }
              if !mark.note.isEmpty { Text(mark.note).font(.caption) }
            }
          }.buttonStyle(.borderless)
          NavigationLink("编辑") {
            BookmarkEditor(mark: mark, client: client, item: item, store: store)
          }
        }
      }
      if !store.next.isEmpty {
        Button("更多书签") { Task { await store.load(client, item: item, after: store.next) } }
      }
      Button("刷新书签") { Task { await store.load(client, item: item) } }
    }
  }

  func markers(duration: Double) -> some View {
    GeometryReader { proxy in
      ForEach(player.marks.rows, id: \.id) { mark in
        Capsule().fill(.orange).frame(width: 3, height: 7)
          .offset(x: max(0, proxy.size.width - 3) * min(1, mark.start / max(duration, 1)))
      }
    }.allowsHitTesting(false)
  }
}

private struct BookmarkEditor: View {
  @State var mark: VideoMark
  let client: PlaybackClient
  let item: String
  let store: BookmarkStore
  @Environment(\.dismiss) private var dismiss
  @State private var confirming = false

  var body: some View {
    Form {
      TextField("名称", text: $mark.name)
      TextField("备注", text: $mark.note, axis: .vertical)
      if !store.error.isEmpty { Text(store.error) }
      Button("保存") { submit(false) }
        .disabled(mark.name.count > 120 || mark.note.count > 2000)
      Button("删除书签", role: .destructive) { confirming = true }
        .confirmationDialog("删除这条书签？", isPresented: $confirming) {
          Button("删除", role: .destructive) { submit(true) }
        }
    }.navigationTitle("编辑书签").disabled(store.saving)
  }

  private func submit(_ remove: Bool) {
    Task {
      await store.save(mark, client: client, item: item, remove: remove)
      if store.error.isEmpty { dismiss() }
    }
  }
}
