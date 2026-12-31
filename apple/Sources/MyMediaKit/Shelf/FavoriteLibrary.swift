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

struct PendingShelfChanges: View {
  let store: ShelfStore
  let loading: Bool
  let retry: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      ShelfSyncNotice(store: store, retry: retry).disabled(loading)
      if store.conflict {
        let saving = store.pending.first?.action == "save"
        if saving {
          Button("将本机修改另存为新片单") { Task { await store.resolve(duplicate: true) } }
        }
        Button(
          saving ? "放弃该片单的全部本机修改，读取服务器版本" : "放弃这次操作，读取服务器版本",
          role: .destructive
        ) {
          Task { await store.resolve(duplicate: false) }
        }
      }
    }.buttonStyle(MediaButtonStyle(.inline)).padding(.horizontal, Cinema.inset)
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
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
  #else
    private var compact: Bool { false }
  #endif
  @State var cards = [String: Clip]()
  @State private var loadedIDs: [String] = []

  var body: some View {
    NavigationStack {
      let favorites = store.data.visibleFavorites
      let ids = favorites.filter { $0.kind == "work" }.map(\.itemID)
      ScrollView {
        if !favorites.isEmpty {
          FavoriteCollection(
            store: store, favorites: favorites, cards: cards, loading: loadedIDs != ids,
            catalog: CatalogClient(store.client.address), compact: compact)
        }
      }
      .scrollDismissesKeyboard(.immediately)
      .overlay {
        if favorites.isEmpty {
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
      .task(id: store.viewingTask(ids)) {
        let clips = await store.available(ids)
        guard !Task.isCancelled else { return }
        loadedIDs = ids
        cards = Dictionary(clips.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
      }
    }.mediaPanelTheme()
  }
}

extension Favorite {
  // Preview one catalog page only. The profile owns paging and filtering.
  func previewWorks(in catalog: CatalogClient) async throws -> [Clip] {
    guard kind == "person", !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      return []
    }
    let query = CatalogQuery(
      library: "", search: name, filter: "", allLibraries: true, group: kind)
    let page = try await catalog.fetch(query.request(after: ""))
    let matches = page.items.filter { !credits($0).isEmpty }
    return CreditRows.groups(matches).prefix(6).compactMap(\.first)
  }
}

struct FavoriteCollection: View {
  let store: ShelfStore
  let favorites: [Favorite]
  let cards: [String: Clip]
  var loading = false
  let catalog: CatalogClient
  var compact = false
  @Environment(\.cinemaStyle) private var style
  @Environment(\.colorScheme) private var scheme
  @State var filter = FavoriteFilter()
  @State private var preview: [Clip] = []

  private var spacing: CGFloat { CGFloat(style.spacing) }
  private var accent: Color { Cinema.link(style.tint, scheme: scheme) }
  private var columns: [GridItem] {
    PosterLayout.favoriteColumns(
      compact: compact, spacing: spacing, minimumWidth: style.posterWidth)
  }

  var body: some View {
    let matches = filter.results(in: favorites, cards: cards)
    let works = matches.filter { $0.kind == "work" }
    let people = matches.filter { $0.kind == "person" }
    let featured = favorites.count == 1 && !filter.filtering ? people.first : nil
    let inset = compact ? 16 : Cinema.inset
    VStack(alignment: .leading, spacing: compact ? 24 : 32) {
      if !store.message.isEmpty { ShelfSyncNotice(store: store) }
      if favorites.count > 1 || filter.filtering {
        FavoriteControls(
          filter: $filter,
          mixed: favorites.contains { $0.kind == "work" }
            && favorites.contains { $0.kind == "person" }
        )
      }
      if matches.isEmpty {
        if loading && filter.scope != .people {
          MediaLoading("正在读取收藏").frame(maxWidth: .infinity)
        } else {
          MediaEmptyState("没有匹配的收藏", systemImage: "magnifyingglass") {
            Button("查看全部收藏") { filter.showAll() }
          }
        }
      } else if let person = featured {
        personLink(person, featured: true)
          .padding(.vertical, compact ? 8 : 24)
          .frame(maxWidth: .infinity)
          .background {
            EllipticalGradient(
              colors: [accent.opacity(0.18), .clear], center: .center,
              startRadiusFraction: 0, endRadiusFraction: 0.5)
          }
        if !preview.isEmpty {
          VStack(alignment: .leading, spacing: 16) {
            MediaHeading("参与作品")
            LazyVGrid(columns: columns, spacing: compact ? spacing : 24) {
              ForEach(preview, id: \.id) { item in
                workLink(item, saved: false)
              }
            }
          }
        }
      } else {
        if !works.isEmpty {
          VStack(alignment: .leading, spacing: 16) {
            heading("影视作品", count: works.count)
            LazyVGrid(columns: columns, spacing: compact ? spacing : 24) {
              ForEach(works, id: \.self) { favorite in
                Group {
                  if let item = cards[favorite.itemID] {
                    workLink(item, saved: true)
                  } else {
                    placeholder(favorite)
                  }
                }.contextMenu { remove(favorite) }
              }
            }
          }
        }
        if !people.isEmpty {
          VStack(alignment: .leading, spacing: 16) {
            heading("演职员", count: people.count)
            LazyVGrid(
              columns: PosterLayout.favoriteColumns(
                compact: compact, spacing: spacing, minimumWidth: 128),
              spacing: 24
            ) {
              ForEach(people, id: \.self) { person in
                personLink(person, featured: false)
              }
            }
          }
        }
      }
    }
    .padding(.vertical, compact ? 16 : 24)
    .containerRelativeFrame(.horizontal, alignment: .leading) { width, _ in
      width - 2 * min(inset, width * 0.05)
    }
    .frame(maxWidth: .infinity)
    .onChange(of: featured) { preview = [] }
    .task(id: featured) {
      guard let featured else { return }
      let results = try? await featured.previewWorks(in: catalog)
      if !Task.isCancelled { preview = results ?? [] }
    }
  }

  private func heading(_ title: String, count: Int) -> some View {
    HStack(alignment: .firstTextBaseline, spacing: 8) {
      MediaHeading(title)
      Text(count.formatted()).font(.body.monospacedDigit()).foregroundStyle(.secondary)
    }.accessibilityElement(children: .combine)
  }

  private func personLink(_ person: Favorite, featured: Bool) -> some View {
    let size: CGFloat = featured ? (compact ? 104 : 144) : (compact ? 80 : 104)
    let portrait = person.favoritePortrait
    return NavigationLink {
      CreditProfile(store: store, person: person, favoritePortrait: portrait)
    } label: {
      VStack(spacing: featured && !compact ? 16 : 12) {
        PersonAvatar(client: store.client, person: person, portrait: portrait, size: size)
          .overlay(alignment: .bottomTrailing) {
            if featured {
              Image(systemName: "heart.fill").font(.title3)
                .foregroundStyle(accent).frame(width: 40, height: 40)
                .background(Cinema.surface(scheme), in: .circle)
            }
          }.accessibilityHidden(true)
        Text(person.name).font(
          featured ? (compact ? .title.bold() : .largeTitle.bold()) : .headline
        )
        .multilineTextAlignment(.center).lineLimit(2)
        if featured {
          HStack(spacing: 6) {
            Text("查看全部作品")
            Image(systemName: "chevron.right").font(.caption.bold())
          }
          .font(.body.weight(.medium)).foregroundStyle(accent)
          .padding(.horizontal, 18).padding(.vertical, 10)
          .background(accent.opacity(0.12), in: .capsule)
        }
      }
    }
    .buttonStyle(MediaCardButtonStyle())
    .accessibilityLabel("演职员，\(person.name)，查看参与作品")
    .contextMenu { remove(person) }
  }

  private func workLink(_ item: Clip, saved: Bool) -> some View {
    NavigationLink {
      ClipDetail(client: store.client, library: item.libraryID, clip: item)
    } label: {
      HomeTile(
        item: item, client: store.client, resume: false, libraryWork: true, saved: saved)
    }.buttonStyle(MediaCardButtonStyle())
  }

  private func placeholder(_ favorite: Favorite) -> some View {
    VStack(alignment: .leading, spacing: 7) {
      RoundedRectangle(cornerRadius: CGFloat(style.radius)).fill(.primary.opacity(0.07))
        .aspectRatio(PosterLayout.aspect, contentMode: .fit)
        .overlay { Image(systemName: "film").font(.largeTitle).foregroundStyle(.secondary) }
      Text(favorite.name).font(.body.weight(.semibold)).lineLimit(2)
      Text(loading ? "正在加载…" : "作品暂不可用").font(.caption).foregroundStyle(.secondary)
    }
  }

  private func remove(_ favorite: Favorite) -> some View {
    Button("取消收藏", systemImage: "heart.slash", role: .destructive) {
      Task { await store.change("unfavorite", favorite: favorite) }
    }
  }
}
