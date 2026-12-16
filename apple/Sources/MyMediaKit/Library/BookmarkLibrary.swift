import SwiftUI

struct BookmarkLibrary: View {
  let client: PlaybackClient
  var embedded = false
  @Environment(\.dismiss) private var dismiss
  @State private var discardID = ""
  @State private var editing: VideoMark?
  @State var store = BookmarkStore()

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
                if change.action == "saveBookmark" {
                  NavigationLink("编辑本机书签") {
                    BookmarkEditor(mark: change.bookmark, client: client, item: "", store: store)
                  }
                  Button("将本机修改另存为新书签") {
                    Task { await store.saveAsNew(change, client: client) }
                  }.buttonStyle(.borderless)
                }
                Button("放弃本机修改", role: .destructive) { discardID = change.bookmark.id }
              }
            }
            Button("重新同步") {
              Task { await store.retryBookmarks(client) }
            }
          }
        }
        ForEach(store.rows, id: \.id) { mark in
          HStack {
            NavigationLink {
              RecordedPlayback(client: client, mark: mark)
            } label: {
              VStack(alignment: .leading, spacing: 4) {
                Text(mark.title).font(.headline)
                Text(
                  [mark.name, historyTime(mark.start)].filter { !$0.isEmpty }.joined(
                    separator: " · "))
                if !mark.note.isEmpty { Text(mark.note).foregroundStyle(.secondary) }
              }
            }
            Button {
              editing = mark
            } label: {
              Label("编辑书签", systemImage: "pencil").labelStyle(.iconOnly).frame(
                width: 44, height: 44)
            }.buttonStyle(.borderless)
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
          store.discardBookmark(identifier, client: client)
        }
      }
      .navigationDestination(item: $editing) { mark in
        BookmarkEditor(mark: mark, client: client, item: "", store: store)
      }
      .navigationTitle("我的书签")
      .toolbar {
        Button("刷新", systemImage: "arrow.clockwise") { Task { await store.load(client) } }
        if !embedded { Button("完成") { dismiss() } }
      }
      .task { if store.rows.isEmpty { await store.load(client) } }
    }.frame(minWidth: 300, minHeight: 360)
  }
}

extension BookmarkStore {
  func retryBookmarks(_ client: PlaybackClient) async {
    await BookmarkJournal.shared.flush(client)
    await load(client)
  }

  func saveAsNew(_ change: WatchRequest, client: PlaybackClient) async {
    do {
      try BookmarkJournal.shared.duplicate(change, address: client.address)
      await retryBookmarks(client)
    } catch { self.error = "书签正在同步或已变更，请刷新后重试。" }
  }

  @discardableResult
  func discardBookmark(_ identifier: String, client: PlaybackClient) -> Task<Void, Never> {
    BookmarkJournal.shared.discard(identifier, address: client.address)
    return Task { await load(client) }
  }
}
