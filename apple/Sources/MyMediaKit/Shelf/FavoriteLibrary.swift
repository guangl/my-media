import SwiftUI

extension ShelfData {
  var visibleFavorites: [Favorite] {
    favorites.filter { $0.kind == "work" || $0.kind == "person" }
  }
}

struct FavoriteLibrary: View {
  let store: ShelfStore
  @Environment(\.dismiss) private var dismiss
  @State var cards = [String: Clip]()
  var body: some View {
    NavigationStack {
      List {
        if !store.message.isEmpty { Text(store.message) }
        let favorites = store.data.visibleFavorites
        if favorites.isEmpty { ContentUnavailableView("暂无收藏", systemImage: "heart") }
        if favorites.contains(where: { $0.kind == "work" }) {
          WorkWall(
            client: store.client, query: WorkQuery(favorites: true), offset: .constant(0),
            limit: 10, grid: false
          ).id(store.data.favorites)
          NavigationLink {
            WorkBrowser(client: store.client, favorites: true)
          } label: {
            Label("查看全部收藏作品", systemImage: "film.stack")
          }
        }
        ForEach(["work", "person"], id: \.self) { kind in
          let group = favorites.filter { $0.kind == kind }
          if !group.isEmpty {
            Section(kind == "work" ? "单独收藏的影视" : "演职员") {
              ForEach(group, id: \.self) { fav in
                NavigationLink {
                  if !fav.tmdbPersonID.isEmpty {
                    PersonDetails(store: store, id: fav.tmdbPersonID, name: fav.name)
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
                      Thumbnail(client: store.client, clip: item, width: 240).frame(
                        width: 54, height: 76
                      )
                      .clipShape(.rect(cornerRadius: 6))
                    }
                    Text(fav.name)
                  }
                }.contextMenu {
                  Button("取消收藏") { Task { await store.change("unfavorite", favorite: fav) } }
                }
              }
            }
          }
        }
      }.navigationTitle("我的收藏")
        #if os(iOS)
          .navigationBarTitleDisplayMode(.inline)
          .toolbar {
            ToolbarItem(placement: .cancellationAction) {
              Button("关闭", systemImage: "xmark") { dismiss() }
            }
          }
        #endif
        .task { await store.sync() }
        .task(id: store.data.favorites) {
          let ids = store.data.favorites.filter { $0.kind == "work" }.map(\.itemID)
          let clips = await store.available(ids)
          cards = Dictionary(clips.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        }
    }
  }
}
