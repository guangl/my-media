import SwiftUI

extension Favorite {
  static func work(_ item: Clip) -> Self {
    var result = Self()
    result.itemID = item.id
    result.kind = "work"
    result.name = item.series.isEmpty ? item.title : item.series
    return result
  }

  static func people(_ item: Clip) -> [Self] {
    var result: [Self] = []
    for key in roles {
      for name in names(item, key) {
        var value = Self()
        value.kind = key == "characters" ? "character" : "person"
        value.name = name
        if !result.contains(value) { result.append(value) }
      }
    }
    return result
  }
}

struct ShelfActions: View {
  let client: PlaybackClient
  let item: Clip
  let episodes: [Clip]
  @State private var adding = false
  @State private var selected = [String]()
  @State private var workFavorite = false
  private var store: ShelfStore { ShelfStore.shared(client) }
  var body: some View {
    Button(workFavorite ? "取消作品收藏" : "收藏作品", systemImage: workFavorite ? "heart.fill" : "heart") {
      let action = workFavorite ? "unfavorite" : "favorite"
      workFavorite.toggle()
      Task { await store.change(action, favorite: .work(item)) }
    }
    .task(id: item.id) {
      workFavorite = item.favorite || store.data.favorites.contains { $0.itemID == item.id }
      if let fresh = try? await client.clips([item.id]).first, !Task.isCancelled,
        store.pending.isEmpty
      {
        workFavorite = fresh.favorite
      }
    }
    let people = Favorite.people(item)
    if !people.isEmpty {
      DisclosureGroup("人物与角色") {
        ForEach(people, id: \.self) { person in
          NavigationLink {
            CreditProfile(store: store, person: person)
          } label: {
            Label(
              person.name + " · "
                + person.credits(item).compactMap { Favorite.labels[$0] }.joined(separator: " / "),
              systemImage: store.data.favorites.contains(person) ? "heart.fill" : "person")
          }
        }
      }
    }
    Menu("加入播放列表") {
      Button("当前版本") { add([item]) }
      if !item.episode.isEmpty {
        Button("整季") { add(episodes.filter { $0.season == item.season }) }
      }
      if episodes.count > 1 { Button("整部作品") { add(episodes) } }
    }
    .sheet(isPresented: $adding) { PlaylistDestination(store: store, items: selected) }
    if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
  }
  private func add(_ rows: [Clip]) {
    let versions = DownloadSelection.versions(rows, preferred: item)
    selected = rows.map(\.id).filter { versions.contains($0) }
    adding = !selected.isEmpty
  }
}

struct PlaylistDestination: View {
  let store: ShelfStore
  let items: [String]
  @Environment(\.dismiss) private var dismiss
  @State private var name = ""
  var body: some View {
    NavigationStack {
      List {
        Section("新建片单") {
          TextField("片单名称", text: $name)
          Button("创建并加入") {
            var list = Playlist.new(items)
            list.title = name
            submit(list)
          }.disabled(
            name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || name.utf8.count > 300)
        }
        Section("已有片单") {
          ForEach(store.data.playlists, id: \.id) { list in
            Button(list.title) { submit(list.appending(items)) }
          }
        }
      }.navigationTitle("加入 \(items.count) 项")
        .toolbar { Button("取消") { dismiss() } }
        .task { await store.sync() }
    }.frame(minWidth: 300, minHeight: 340)
  }

  private func submit(_ list: Playlist) {
    Task { await store.change("save", list: list) }
    dismiss()
  }
}
