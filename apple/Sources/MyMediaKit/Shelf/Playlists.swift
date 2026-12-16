import SwiftProtobuf
import SwiftUI
import UniformTypeIdentifiers

struct PlaylistFile: FileDocument {
  static let readableContentTypes: [UTType] = [.json]
  let playlist: Playlist
  init(_ list: Playlist) { playlist = list }
  init(configuration: ReadConfiguration) throws {
    guard let bytes = configuration.file.regularFileContents else { throw URLError(.badURL) }
    playlist = try Self.decode(bytes)
  }
  static func decode(_ bytes: Data) throws -> Playlist {
    guard bytes.count <= 1_000_000 else { throw URLError(.dataLengthExceedsMaximum) }
    var list = try Playlist(jsonUTF8Data: bytes)
    list.items = list.items.map { $0.lowercased() }
    list.coverID = list.coverID.lowercased()
    guard list.valid, Set(list.items).count == list.items.count,
      list.items.allSatisfy({ UUID(uuidString: $0) != nil }),
      list.coverID.isEmpty || list.items.contains(list.coverID)
    else { throw URLError(.badServerResponse) }
    list.id = UUID().uuidString.lowercased()
    list.revision = 0
    list.currentID = ""
    list.pinned = false
    return list
  }
  func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
    FileWrapper(regularFileWithContents: try playlist.jsonUTF8Data())
  }
}

struct PlaylistEditor: View {
  let store: ShelfStore
  @State private var draft: Playlist
  @State var clips: [Clip] = []
  @State private var marked = Set<String>()
  @Environment(\.dismiss) private var dismiss

  init(store: ShelfStore, list: Playlist, marked: Set<String> = []) {
    _marked = State(initialValue: marked)
    self.store = store
    _draft = State(initialValue: list)
  }

  var body: some View {
    NavigationStack {
      List {
        Section {
          TextField("片单名称", text: $draft.title)
          TextField("简介", text: $draft.summary, axis: .vertical)
          Toggle("固定到首页", isOn: $draft.pinned)
          Picker("封面", selection: $draft.coverID) {
            Text("第一项").tag("")
            ForEach(clips, id: \.id) { Text($0.display).tag($0.id) }
          }
        }
        Section("拖动排序，点选后批量移除") {
          ForEach(draft.items, id: \.self) { id in
            Button {
              if !marked.insert(id).inserted { marked.remove(id) }
            } label: {
              Label(
                clips.first(where: { $0.id == id })?.display ?? id,
                systemImage: marked.contains(id) ? "checkmark.circle.fill" : "circle")
            }
          }.onMove { indices, target in draft.items.move(fromOffsets: indices, toOffset: target) }
          if !marked.isEmpty {
            Button("移除所选（\(marked.count)）", role: .destructive) {
              draft.removeSelection(&marked, clips: &clips)
            }
          }
        }
      }.navigationTitle("编辑播放列表")
        .toolbar {
          ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
          #if os(iOS)
            ToolbarItem(placement: .automatic) { EditButton() }
          #endif
          ToolbarItem(placement: .confirmationAction) {
            Button("保存") {
              let value = draft
              Task { await store.change("save", list: value) }
              dismiss()
            }.disabled(!draft.valid)
          }
        }
        .task { clips = await store.available(draft.items) }
    }.frame(minWidth: 300, minHeight: 380)
  }
}

extension Playlist {
  mutating func removeSelection(_ marked: inout Set<String>, clips: inout [Clip]) {
    items.removeAll { marked.contains($0) }
    clips.removeAll { marked.contains($0.id) }
    if marked.contains(coverID) { coverID = "" }
    marked = []
  }

  static func new(_ ids: [String] = []) -> Self {
    var list = Self()
    list.id = UUID().uuidString.lowercased()
    list.items = ids
    return list
  }
  var valid: Bool {
    !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && !title.contains("\0") && !summary.contains("\0") && title.utf8.count <= 300
      && summary.utf8.count <= 6000 && items.count <= 5000
  }
  func appending(_ ids: [String]) -> Self {
    var copy = self
    var seen = Set(items)
    copy.items += ids.filter { seen.insert($0).inserted }
    return copy
  }
}

extension ShelfStore {
  func available(_ ids: [String]) async -> [Clip] {
    if let clips = try? await client.clips(ids) { return clips }
    guard let store = DownloadStore.shared else { return [] }
    return ids.compactMap { id in
      guard let copy = try? store.lookup(client.address, item: id), store.localFile(copy) != nil
      else { return nil }
      return copy.clip
    }
  }
}

struct PlaylistView: View {
  let store: ShelfStore
  let id: String
  @State var clips: [Clip] = []
  @State private var editing = false
  @State private var deleting = false
  @State private var exporting = false
  @State private var status = ""
  @Environment(\.dismiss) private var dismiss
  var body: some View {
    if let list = store.data.playlists.first(where: { $0.id == id }) {
      List {
        if let cover = clips.first(where: { $0.id == list.coverID }) ?? clips.first {
          Thumbnail(client: store.client, clip: cover).frame(height: 180)
        }
        if !list.summary.isEmpty { Text(list.summary) }
        if !status.isEmpty { Text(status) }
        if let current = clips.first(where: { $0.id == list.currentID && $0.playable })
          ?? clips.first(where: { $0.playable })
        {
          play(current, title: list.currentID.isEmpty ? "顺序播放" : "继续播放")
          if let random = clips.filter(\.playable).randomElement() {
            play(random, title: "随机播放", mode: "shuffle")
          }
          play(current, title: "循环播放", mode: "loop")
          Button("下载整个片单") {
            guard let downloads = DownloadStore.shared else {
              status = "无法打开本机下载，请检查可用空间。"
              return
            }
            downloads.enqueue(clips, server: store.client.address)
            let unavailable = list.items.count - clips.filter(\.playable).count
            status = "已处理片单，详情请查看本机下载。"
            if unavailable > 0 { status += "其中 \(unavailable) 项不可用。" }
            if !downloads.message.isEmpty { status += downloads.message }
          }
        }
        if clips.count < list.items.count { Text("有条目不可用或尚未下载。").foregroundStyle(.secondary) }
        ForEach(clips, id: \.id) { item in play(item, title: item.display).disabled(!item.playable)
        }
        Button("编辑片单") { editing = true }
        Button("导出 JSON") { exporting = true }
        Button("删除片单", role: .destructive) { deleting = true }
      }.navigationTitle(list.title)
        .task(id: list.items) { clips = await store.available(list.items) }
        .sheet(isPresented: $editing) { PlaylistEditor(store: store, list: list) }
        .fileExporter(
          isPresented: $exporting, document: PlaylistFile(list), contentType: .json,
          defaultFilename: list.title
        ) { result in
          if case .failure = result { status = "导出失败" }
        }
        .confirmationDialog("删除片单？原始文件不受影响。", isPresented: $deleting) {
          Button("删除", role: .destructive) {
            dismiss()
            Task { await store.change("delete", list: list) }
          }
        }
    } else {
      Text("片单已删除")
    }
  }

  private func play(_ item: Clip, title: String, mode: String = "next") -> some View {
    NavigationLink(title) {
      PlayerScreen(
        client: store.client, clip: item, episodes: clips, mode: "auto", playlistID: id,
        playMode: mode)
    }
  }
}
