import SwiftUI

struct FavoriteLibrary: View {
  let store: ShelfStore
  @State private var category = ""
  @State var cards = [String: Clip]()
  var body: some View {
    NavigationStack {
      List {
        Picker("收藏类型", selection: $category) {
          Text("全部").tag("")
          Text("作品").tag("work")
          Text("人物").tag("person")
          Text("角色").tag("character")
        }.pickerStyle(.segmented).labelsHidden()
        if !store.message.isEmpty { Text(store.message) }
        let favorites = store.data.favorites.filter { category.isEmpty || $0.kind == category }
        if favorites.isEmpty { ContentUnavailableView("暂无收藏", systemImage: "heart") }
        ForEach(favorites, id: \.self) { fav in
          NavigationLink {
            if !fav.tmdbPersonID.isEmpty {
              PersonDetails(store: store, id: fav.tmdbPersonID, name: fav.name)
            } else if !fav.bangumiCharacterID.isEmpty {
              CharacterDetails(store: store, id: fav.bangumiCharacterID, name: fav.name)
            } else if fav.kind != "work" {
              CreditProfile(store: store, person: fav)
            } else if let item = cards[fav.itemID] {
              ClipDetail(client: store.client, library: item.libraryID, clip: item)
            } else {
              Text("作品暂不可用")
            }
          } label: {
            HStack {
              if let item = cards[fav.itemID] {
                Thumbnail(client: store.client, clip: item, width: 240).frame(width: 54, height: 76)
                  .clipShape(.rect(cornerRadius: 6))
              }
              Text(fav.displayName)
            }
          }.contextMenu {
            Button("取消收藏") { Task { await store.change("unfavorite", favorite: fav) } }
          }
        }
      }.navigationTitle("收藏").task { await store.sync() }
        .task(id: store.data.favorites) {
          let ids = store.data.favorites.filter { $0.kind == "work" }.map(\.itemID)
          let clips = await store.available(ids)
          cards = Dictionary(clips.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        }
    }
  }
}
