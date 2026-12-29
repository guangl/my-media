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
    let favorites = store.data.visibleFavorites.prefix(row.limit)
    if favorites.count == 1, let person = favorites.first, person.kind == "person" {
      link(person, compact: true).frame(maxWidth: 440, alignment: .leading)
    } else {
      let compact = favorites.contains { $0.kind == "person" }
      ScrollView(.horizontal, showsIndicators: false) {
        LazyHStack(alignment: .top, spacing: CGFloat(style.spacing)) {
          ForEach(favorites, id: \.self) { favorite in
            link(favorite, compact: compact)
              .frame(width: compact ? 264 : posterWidth)
          }
        }.padding(.vertical, 5)
      }
    }
  }

  private var posterWidth: CGFloat {
    #if os(macOS)
      CGFloat(style.posterWidth ?? 162)
    #else
      CGFloat(style.posterWidth ?? 110)
    #endif
  }

  private func link(_ favorite: Favorite, compact: Bool) -> some View {
    let item = favorite.kind == "work" ? clips[favorite.itemID] : nil
    return NavigationLink {
      if let item {
        ClipDetail(client: client, library: item.libraryID, clip: item)
      } else if favorite.kind == "person" {
        CreditProfile(store: store, person: favorite, favoritePortrait: favorite.favoritePortrait)
      } else {
        MediaInlineState("作品不可用", icon: "exclamationmark.circle")
      }
    } label: {
      if compact {
        HomeFavoriteCard(client: client, favorite: favorite, item: item)
      } else if let item {
        HomeTile(item: item, client: client, resume: false, libraryWork: true, saved: true)
      } else {
        VStack(alignment: .leading, spacing: 7) {
          RoundedRectangle(cornerRadius: CGFloat(style.radius)).fill(.primary.opacity(0.07))
            .aspectRatio(PosterLayout.aspect, contentMode: .fit)
            .overlay { Image(systemName: "film").font(.largeTitle).foregroundStyle(.secondary) }
          Text(favorite.name).font(.body.weight(.semibold)).lineLimit(1)
          Text("作品不可用").font(.caption).foregroundStyle(.secondary)
        }
      }
    }
    .buttonStyle(MediaCardButtonStyle())
    .contextMenu {
      Button("取消收藏", systemImage: "heart.slash", role: .destructive) {
        Task { await store.change("unfavorite", favorite: favorite) }
      }
    }
  }
}

struct HomeFavoriteCard: View {
  let client: PlaybackClient
  let favorite: Favorite
  let item: Clip?

  private var subtitle: String {
    if favorite.kind == "person" { return "查看参与作品" }
    return item == nil ? "作品不可用" : "查看作品详情"
  }

  var body: some View {
    HStack(spacing: 14) {
      if favorite.kind == "person" {
        PersonAvatar(
          client: client, person: favorite, portrait: favorite.favoritePortrait, size: 60)
      } else if let item {
        PosterCover(client: client, clip: item).frame(width: 40)
      } else {
        Image(systemName: "film").frame(width: 40, height: 60).foregroundStyle(.secondary)
      }
      VStack(alignment: .leading, spacing: 4) {
        Text(favorite.name).font(.headline).lineLimit(2)
        Text(subtitle)
          .font(.subheadline).foregroundStyle(.secondary)
      }.frame(maxWidth: .infinity, alignment: .leading)
      Image(systemName: "chevron.right").font(.footnote.bold())
        .foregroundStyle(.tertiary).accessibilityHidden(true)
    }.mediaCard()
  }
}
