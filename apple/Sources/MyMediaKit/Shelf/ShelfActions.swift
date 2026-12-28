import MyMediaUI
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
    CreditIndex(item).people
  }
}

struct ShelfActions: View {
  let client: PlaybackClient
  let item: Clip
  let episodes: [Clip]
  var compact = false
  var detailBar = false
  @State private var adding = false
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
      guard store.pending.isEmpty else { return }
      if let favorite = CatalogPreviewStore.shared.favorite(
        endpoint: client.address, item: item.id, since: store.favoriteChanged)
      {
        workFavorite = favorite
        return
      }
      if let fresh = try? await client.clips([item.id]).first, !Task.isCancelled,
        store.pending.isEmpty
      {
        workFavorite = fresh.favorite
      }
    }
    if !compact { CreditLinks(store: store, item: item) }
    Button {
      adding = true
    } label: {
      if detailBar {
        Label("加入播放列表", systemImage: "text.badge.plus")
      } else if compact {
        CinemaCircle(title: "加入播放列表", icon: "text.badge.plus")
      } else {
        Text("加入播放列表")
      }
    }
    .sheet(isPresented: $adding) {
      PlaylistDestination(
        store: store, selection: PlaylistSelection(item: item, episodes: episodes), source: item)
    }
    if !compact && !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
  }

  static func playlistItems(_ rows: [Clip], preferred: Clip) -> [String] {
    let versions = DownloadSelection.versions(rows, preferred: preferred)
    return rows.map(\.id).filter { versions.contains($0) }
  }
}

struct PlaylistSelection {
  let current: [String]
  var season: [String] = []
  var series: [String] = []

  init(items: [String]) { current = items }

  @MainActor init(item: Clip, episodes: [Clip]) {
    current = item.playable && !item.id.isEmpty ? [item.id] : []
    guard !item.episode.isEmpty else { return }
    var rows = episodes
    if !rows.contains(where: { $0.id == item.id }) { rows.append(item) }
    let ids = ShelfActions.playlistItems(rows, preferred: item)
    let sameSeason = Set(rows.filter { $0.season == item.season }.map(\.id))
    season = ids.filter { sameSeason.contains($0) }
    series = ids
  }
}

extension ShelfStore {
  func addToPlaylist(_ list: Playlist, items: [String]) async -> String {
    guard !items.isEmpty else { return "没有可加入的播放条目" }
    let updated = list.appending(items)
    guard updated.items.count > list.items.count else { return "已在「" + list.title + "」中" }
    guard updated.valid else { return "请检查片单名称和条目数量，最多可加入 5000 项。" }
    guard !conflict else { return message }
    await change("save", list: updated)
    if conflict { return message }
    if pending.contains(where: { $0.action == "save" && $0.playlist.id == updated.id }) {
      return "已保存在本机，等待同步"
    }
    guard let saved = data.playlists.first(where: { $0.id == updated.id }),
      Set(items).isSubset(of: saved.items)
    else { return "未能确认播放列表已保存，请刷新后重试。" }
    return "已加入「" + saved.title + "」"
  }
}

struct PlaylistDestination: View {
  let store: ShelfStore
  let selection: PlaylistSelection
  let source: Clip?
  @State private var complete: PlaylistSelection?
  @State private var batchFailed = false
  enum Scope { case current, season, series }
  @Environment(\.dismiss) private var dismiss
  @State private var scope = Scope.current
  @State private var name = ""
  @State private var saving = false
  @State private var result = ""

  init(store: ShelfStore, selection: PlaylistSelection, source: Clip? = nil) {
    self.source = source
    self.store = store
    self.selection = selection
  }

  init(store: ShelfStore, items: [String]) {
    self.init(store: store, selection: PlaylistSelection(items: items))
  }

  private var items: [String] {
    switch scope {
    case .current: selection.current
    case .season: (complete ?? selection).season
    case .series: (complete ?? selection).series
    }
  }

  @State private var creating = false

  var scopeOptions: [(Scope, String)] {
    var options: [(Scope, String)] = [(.current, "本集")]
    if selection.season.count > selection.current.count { options.append((.season, "本季")) }
    options.append((.series, "整部作品"))
    return options
  }

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          if selection.series.count > selection.current.count {
            MediaChoiceGroup("加入范围", selection: $scope, options: scopeOptions)
          }
          if scope != .current && source?.supportsEpisodes == true && complete == nil {
            if batchFailed {
              MediaInlineState("读取失败，请重新选择范围", icon: "exclamationmark.circle")
            } else {
              MediaLoading("正在读取完整集数")
            }
          } else if items.isEmpty {
            MediaInlineState("当前条目不可播放，无法加入播放列表。", icon: "exclamationmark.circle")
          } else {
            ForEach(store.data.playlists, id: \.id) { list in
              Button {
                submit(list)
              } label: {
                HStack {
                  PlaylistRow(store: store, list: list)
                  let included = Set(items).isSubset(of: list.items)
                  Image(systemName: included ? "checkmark.circle.fill" : "plus.circle")
                    .font(.title2).foregroundStyle(.tint)
                    .accessibilityLabel(included ? "已加入" : "加入")
                }
              }.buttonStyle(MediaCardButtonStyle())
            }
            if creating || store.data.playlists.isEmpty {
              HStack {
                TextField("播放列表名称", text: $name).textFieldStyle(.roundedBorder)
                Button("创建并加入") {
                  var list = Playlist.new()
                  list.title = name.trimmingCharacters(in: .whitespacesAndNewlines)
                  submit(list)
                }.buttonStyle(MediaButtonStyle(.primary))
                  .disabled(
                    name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                      || name.utf8.count > 300)
              }
            } else {
              Button("新建播放列表", systemImage: "plus") { creating = true }
                .buttonStyle(MediaButtonStyle(.capsule))
            }
          }
        }.padding(Cinema.inset)
      }
      .disabled(saving)
      .navigationTitle("加入播放列表")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("关闭", systemImage: "xmark") { dismiss() }.disabled(saving)
        }
      }
      .interactiveDismissDisabled(saving)
      .overlay { if saving { MediaLoading() } }
      .alert(result, isPresented: Binding(get: { !result.isEmpty }, set: { _ in result = "" })) {
        Button("好") { dismiss() }
      }
      .task { await store.sync() }
      .task(id: scope != .current) {
        guard scope != .current, complete == nil, let source, source.supportsEpisodes else {
          return
        }
        batchFailed = false
        do {
          let rows = try await EpisodeSection.load(
            client: store.client, library: source.libraryID, clip: source, compact: true
          ).rows
          complete = PlaylistSelection(item: source, episodes: rows)
        } catch { if !Task.isCancelled { batchFailed = true } }
      }
    }.frame(minWidth: 300, minHeight: 340).mediaPanelTheme()
      #if os(iOS)
        .presentationBackground(Color(uiColor: .systemBackground))
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
      #endif
  }

  private func submit(_ list: Playlist) {
    guard !saving else { return }
    saving = true
    let ids = items
    Task {
      result = await store.addToPlaylist(list, items: ids)
      saving = false
    }
  }
}

struct CreditLinks: View {
  let store: ShelfStore
  let item: Clip
  @State var expanded = false
  var body: some View {
    let index = CreditIndex(item)
    let people = index.people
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
                + index.label(for: person),
              systemImage: store.data.favorites.contains(where: person.matchesIdentity)
                ? "heart.fill" : "person")
          }
        }
      }
    }
  }
}
