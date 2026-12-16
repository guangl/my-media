import SwiftUI

struct PlaylistRow: View {
  let store: ShelfStore
  let list: Playlist
  @State private var cover: Clip?

  var body: some View {
    HStack(spacing: 14) {
      RoundedRectangle(cornerRadius: 10).fill(.secondary.opacity(0.12))
        .frame(width: 52, height: 70)
        .overlay {
          if let cover {
            Thumbnail(client: store.client, clip: cover, width: 480, fill: true)
          } else {
            Image(systemName: "play.rectangle.on.rectangle").foregroundStyle(.secondary)
          }
        }.clipShape(.rect(cornerRadius: 10))
      VStack(alignment: .leading, spacing: 5) {
        Text(list.title).font(.headline).lineLimit(2)
        Text("\(list.items.count) 项").font(.subheadline).foregroundStyle(.secondary)
      }
      Spacer()
      if list.pinned { Image(systemName: "pin.fill").foregroundStyle(.secondary) }
    }
    .contentShape(Rectangle())
    .task(id: list.coverID.isEmpty ? list.items.first : list.coverID) {
      let id = list.coverID.isEmpty ? list.items.first : list.coverID
      cover = nil
      if let id {
        let item = await store.available([id]).first
        if !Task.isCancelled { cover = item }
      }
    }
  }
}

struct PlaylistLibrary: View {
  let store: ShelfStore
  @State private var creating = false
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      List {
        if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
        ForEach(store.data.playlists, id: \.id) { list in
          NavigationLink {
            PlaylistView(store: store, id: list.id)
          } label: {
            PlaylistRow(store: store, list: list)
          }
        }
      }
      .listStyle(.plain)
      .overlay {
        if store.data.playlists.isEmpty && store.message.isEmpty {
          ContentUnavailableView {
            Label("暂无播放列表", systemImage: "play.rectangle.on.rectangle")
          } actions: {
            Button("新建播放列表") { creating = true }.buttonStyle(.borderedProminent)
          }
        }
      }
      .navigationTitle("播放列表")
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("关闭", systemImage: "xmark") { dismiss() }
        }
        ToolbarItem(placement: .primaryAction) {
          Button("新建播放列表", systemImage: "plus") { creating = true }
        }
      }
      .sheet(isPresented: $creating) { PlaylistEditor(store: store, list: .new()) }
      .task { await store.sync() }
    }.frame(minWidth: 300, minHeight: 380)
  }
}
