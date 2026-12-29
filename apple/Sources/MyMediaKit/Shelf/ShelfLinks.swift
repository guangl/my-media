import MyMediaAPI
import MyMediaUI
import SwiftUI

struct ShelfPlaylistLinks: View {
  let store: ShelfStore
  let row: HomeRow
  let featured: Bool

  var body: some View {
    ForEach(store.data.playlists.prefix(row.limit), id: \.id) { list in
      NavigationLink {
        PlaylistView(store: store, id: list.id).mediaDestination()
      } label: {
        PlaylistRow(store: store, list: list, featured: featured)
      }.buttonStyle(MediaCardButtonStyle())
    }
  }
}

struct ShelfFavoriteLinks: View {
  @Environment(\.cinemaStyle) private var style
  let store: ShelfStore
  let row: HomeRow
  let clips: [String: Clip]
  private var client: PlaybackClient { store.client }

  var body: some View {
    ForEach(store.data.visibleFavorites.prefix(row.limit), id: \.self) { favorite in
      NavigationLink {
        if favorite.kind == "work", let item = clips[favorite.itemID] {
          ClipDetail(client: client, library: item.libraryID, clip: item)
        } else if favorite.kind != "work" {
          CreditProfile(store: store, person: favorite)
        } else {
          MediaInlineState("作品不可用", icon: "exclamationmark.circle")
        }
      } label: {
        #if os(macOS)
          Group {
            if favorite.kind == "work", let item = clips[favorite.itemID] {
              HomeTile(item: item, client: client, resume: false, libraryWork: true, saved: true)
            } else {
              VStack(alignment: .leading, spacing: 7) {
                RoundedRectangle(cornerRadius: CGFloat(style.radius)).fill(.primary.opacity(0.07))
                  .aspectRatio(PosterLayout.aspect, contentMode: .fit)
                  .overlay {
                    Image(systemName: favorite.kind == "work" ? "film" : "person.crop.circle")
                      .font(.largeTitle).foregroundStyle(.secondary)
                  }
                Text(favorite.displayName).font(.subheadline.weight(.semibold)).lineLimit(1)
              }
            }
          }.frame(width: CGFloat(style.posterWidth ?? 162))
        #else
          Label(favorite.displayName, systemImage: favorite.kind == "work" ? "film" : "person")
        #endif
      }
      #if os(macOS)
        .buttonStyle(MediaCardButtonStyle())
      #endif
      .contextMenu {
        Button("取消收藏") { Task { await store.change("unfavorite", favorite: favorite) } }
      }
    }
  }
}
