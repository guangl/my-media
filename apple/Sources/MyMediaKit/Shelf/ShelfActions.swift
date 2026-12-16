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
    let links = item.creditLinks
    for key in roles {
      for name in names(item, key) {
        var value = Self()
        value.kind = key == "characters" ? "character" : "person"
        value.name = name
        let identified = links.filter {
          $0.field == key && $0.name == name && !item.locked.contains(key)
        }.map(\.target)
        for candidate in (identified.isEmpty ? [value] : identified)
        where !result.contains(where: candidate.matchesIdentity) {
          result.append(candidate)
        }
      }
    }
    return result
  }
}

struct ShelfActions: View {
  let client: PlaybackClient
  let item: Clip
  let episodes: [Clip]
  var compact = false
  var detailBar = false
  @State private var adding = false
  @State private var preferencesOpen = false
  @State private var selected = [String]()
  @State private var workFavorite = false
  private var store: ShelfStore { ShelfStore.shared(client) }
  var body: some View {
    Button {
      let action = workFavorite ? "unfavorite" : "favorite"
      workFavorite.toggle()
      Task { await store.change(action, favorite: .work(item)) }
    } label: {
      let title = workFavorite ? "取消作品收藏" : "收藏作品"
      let symbol = workFavorite ? "heart.fill" : "heart"
      if detailBar {
        Label(title, systemImage: workFavorite ? "star.fill" : "star")
      } else if compact {
        CinemaCircle(title: title, icon: symbol)
      } else {
        Label(title, systemImage: symbol)
      }
    }
    .task(id: item.id) {
      if let change = store.pending.last(where: {
        $0.favorite.itemID == item.id && $0.favorite.kind == "work"
      }) {
        workFavorite = change.action == "favorite"
      } else {
        workFavorite = item.favorite || store.data.favorites.contains { $0.itemID == item.id }
      }
      if let fresh = try? await client.clips([item.id]).first, !Task.isCancelled,
        store.pending.isEmpty
      {
        workFavorite = fresh.favorite
      }
    }
    if !compact { CreditLinks(store: store, item: item) }
    Menu {
      Button("作品播放偏好", systemImage: "slider.horizontal.3") { preferencesOpen = true }
      Divider()
      Section("加入播放列表") {
        Button("当前版本") { add([item]) }
        if !item.episode.isEmpty && episodes.count > 1 {
          Button("整季") { add(episodes.filter { $0.season == item.season }) }
        }
        if episodes.count > 1 { Button("整部作品") { add(episodes) } }
      }
    } label: {
      if detailBar {
        Label("加入播放列表与播放偏好", systemImage: "text.badge.plus")
      } else if compact {
        CinemaCircle(title: "更多", icon: "ellipsis")
      } else {
        Text("更多")
      }
    }.menuStyle(.button).menuIndicator(.hidden)
      .sheet(isPresented: $preferencesOpen) {
        let preferences = TrackPreferences(item, server: client.address)
        if let scope = preferences.scope {
          WorkPlaybackSettings(scope: scope, preferences: preferences)
        }
      }
      .sheet(isPresented: $adding) { PlaylistDestination(store: store, items: selected) }
    if !compact && !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
  }
  private func add(_ rows: [Clip]) {
    selected = Self.playlistItems(rows, preferred: item)
    adding = !selected.isEmpty
  }

  static func playlistItems(_ rows: [Clip], preferred: Clip) -> [String] {
    let versions = DownloadSelection.versions(rows, preferred: preferred)
    return rows.map(\.id).filter { versions.contains($0) }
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

struct CreditLinks: View {
  let store: ShelfStore
  let item: Clip
  @State var expanded = false
  var body: some View {
    let people = Favorite.people(item)
    if !people.isEmpty || (item.provider == "bangumi" && !item.externalID.isEmpty) {
      DisclosureGroup("人物与角色", isExpanded: $expanded) {
        if item.provider == "bangumi" && !item.externalID.isEmpty {
          NavigationLink("查看 Bangumi 角色与声优") {
            CharacterCast(store: store, id: item.externalID, title: item.title)
          }
        }
        ForEach(people, id: \.self) { person in
          NavigationLink {
            CreditProfile(store: store, person: person)
          } label: {
            Label(
              person.displayName + " · "
                + person.credits(item).compactMap { Favorite.labels[$0] }.joined(separator: " / "),
              systemImage: store.data.favorites.contains(where: person.matchesIdentity)
                ? "heart.fill" : "person")
          }
        }
      }
    }
  }
}
