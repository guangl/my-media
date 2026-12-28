import MyMediaUI
import SwiftUI

extension ShelfData {
  var visibleFavorites: [Favorite] {
    favorites.filter { $0.kind == "work" || $0.kind == "person" }
  }
}

struct ShelfSyncNotice: View {
  let store: ShelfStore
  var retry: (() -> Void)?

  var body: some View {
    let message = store.message.isEmpty ? "未能加载媒体库。" : store.message
    let kind: MediaNoticeKind = store.pending.isEmpty ? .error : .warning
    if let retry, !store.conflict {
      MediaNotice(message, kind) { MediaRetry(action: retry) }
    } else {
      MediaNotice(message, kind)
    }
  }
}

struct ShelfSyncState<Empty: View>: View {
  let store: ShelfStore
  @ViewBuilder let empty: () -> Empty

  var body: some View {
    if store.busy {
      MediaLoading()
    } else if !store.message.isEmpty {
      MediaEmptyState(store.message, systemImage: "icloud.slash") {
        Button("重试") { Task { await store.sync() } }
      }
    } else {
      empty()
    }
  }
}

struct FavoriteLibrary: View {
  let store: ShelfStore
  @Environment(\.dismiss) private var dismiss
  @State var cards = [String: Clip]()
  var body: some View {
    NavigationStack {
      List {
        let favorites = store.data.visibleFavorites
        if !favorites.isEmpty && !store.message.isEmpty { ShelfSyncNotice(store: store) }

        ForEach(["work", "person"], id: \.self) { kind in
          let group = favorites.filter { $0.kind == kind }
          if !group.isEmpty {
            Section(kind == "work" ? "影视作品" : "演职员") {
              ForEach(group, id: \.self) { fav in
                NavigationLink {
                  if fav.kind != "work" {
                    CreditProfile(store: store, person: fav)
                  } else if let item = cards[fav.itemID] {
                    ClipDetail(client: store.client, library: item.libraryID, clip: item)
                  } else {
                    MediaInlineState("作品暂不可用", icon: "exclamationmark.circle")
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
      }
      .scrollContentBackground(.hidden)
      .overlay {
        if store.data.visibleFavorites.isEmpty {
          ShelfSyncState(store: store) { MediaFavoritesEmptyState() }
        }
      }.mediaPage().navigationTitle("我的收藏")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("关闭", systemImage: "xmark") { dismiss() }
          }
        }
      #endif
      .task { await store.sync() }
      .task(id: store.viewingTask(store.data.favorites)) {
        let ids = store.data.favorites.filter { $0.kind == "work" }.map(\.itemID)
        let clips = await store.available(ids)
        guard !Task.isCancelled else { return }
        cards = Dictionary(clips.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
      }
    }.mediaPanelTheme()
  }
}
