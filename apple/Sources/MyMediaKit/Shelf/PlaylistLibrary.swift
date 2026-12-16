import SwiftUI
import UniformTypeIdentifiers

struct PlaylistLibrary: View {
  let store: ShelfStore
  @State private var creating = false
  @State private var importing = false
  @State private var error = ""
  @Environment(\.dismiss) private var dismiss

  static func read(_ url: URL) throws -> Playlist {

    let accessed = url.startAccessingSecurityScopedResource()
    defer { if accessed { url.stopAccessingSecurityScopedResource() } }
    guard let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize,
      size <= 1_000_000
    else { throw URLError(.dataLengthExceedsMaximum) }
    return try PlaylistFile.decode(Data(contentsOf: url))
  }

  var body: some View {
    NavigationStack {
      List {
        Button("新建播放列表") { creating = true }
        Button("从当前服务器的 JSON 片单导入") { importing = true }
        if !error.isEmpty { Text(error) }
        if !store.message.isEmpty { Text(store.message) }
        ForEach(store.data.playlists, id: \.id) { list in
          NavigationLink(list.title + " · \(list.items.count) 项") {
            PlaylistView(store: store, id: list.id)
          }
        }
      }.navigationTitle("播放列表")
        .toolbar { Button("完成") { dismiss() } }
        .sheet(isPresented: $creating) { PlaylistEditor(store: store, list: .new()) }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
          do {
            let list = try Self.read(result.get())
            error = ""
            Task { await store.change("save", list: list) }
          } catch { self.error = "无法导入，请检查文件格式及条目 ID。" }
        }
        .task { await store.sync() }
    }.frame(minWidth: 300, minHeight: 380)
  }
}
