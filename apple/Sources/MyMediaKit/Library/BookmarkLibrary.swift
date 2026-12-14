import SwiftUI

struct BookmarkLibrary: View {
  let client: PlaybackClient
  @Environment(\.dismiss) private var dismiss
  @State private var discardID = ""
  @State private var store = BookmarkStore()

  var body: some View {
    NavigationStack {
      List {
        if !store.error.isEmpty { Text(store.error) }
        if !store.pending.isEmpty {
          Section("本机待同步") {
            ForEach(store.pending, id: \.bookmark.id) { change in
              VStack(alignment: .leading) {
                Text(
                  (change.action == "deleteBookmark" ? "删除 · " : "保存 · ") + change.bookmark.title)
                Text(clockText(change.bookmark.start) + " " + change.bookmark.name)
                if !change.bookmark.note.isEmpty { Text(change.bookmark.note) }
                Button("放弃本机修改", role: .destructive) { discardID = change.bookmark.id }
              }
            }
            Button("重新同步") {
              Task {
                await BookmarkJournal.shared.flush(client)
                await store.load(client)
              }
            }
          }
        }
        ForEach(store.rows, id: \.id) { mark in
          NavigationLink {
            PlayerScreen(
              client: client, clip: clip(mark), episodes: [], mode: "auto", initialMark: mark)
          } label: {
            VStack(alignment: .leading, spacing: 4) {
              Text(mark.title).font(.headline)
              Text(
                mark.name.isEmpty
                  ? clockText(mark.start) : mark.name + " · " + clockText(mark.start))
              if !mark.note.isEmpty { Text(mark.note).foregroundStyle(.secondary) }
            }
          }
        }
        if !store.next.isEmpty {
          Button("加载更多") { Task { await store.load(client, after: store.next) } }
        }
      }
      .overlay {
        if store.rows.isEmpty && store.pending.isEmpty && store.error.isEmpty {
          ContentUnavailableView(
            "暂无书签", systemImage: "bookmark",
            description: Text("播放时点击书签图标，保存当前位置。"))
        }
      }
      .confirmationDialog(
        "放弃这条待同步的修改？已同步的书签不会被删除。",
        isPresented: Binding(
          get: { !discardID.isEmpty }, set: { if !$0 { discardID = "" } }
        ), presenting: discardID
      ) { identifier in
        Button("放弃修改", role: .destructive) {
          BookmarkJournal.shared.discard(identifier, address: client.address)
          Task { await store.load(client) }
        }
      }
      .navigationTitle("所有书签")
      .toolbar {
        Button("刷新", systemImage: "arrow.clockwise") { Task { await store.load(client) } }
        Button("完成") { dismiss() }
      }
      .task { await store.load(client) }
    }.frame(minWidth: 300, minHeight: 360)
  }

  private func clip(_ mark: VideoMark) -> Clip {
    var item = Clip()
    item.id = mark.itemID
    item.title = mark.title
    return item
  }
}
