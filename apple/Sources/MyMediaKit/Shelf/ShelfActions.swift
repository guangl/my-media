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
    .mediaSheet(isPresented: $adding) {
      PlaylistDestination(
        store: store, selection: PlaylistSelection(item: item, episodes: episodes), source: item
      )
      .id(item.id)
    }
    if !compact && !store.message.isEmpty { ShelfSyncNotice(store: store) }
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
  @State private var batches = [Scope: PlaylistBatch]()
  @State private var selected: Set<String>?
  private struct BatchLoad: Equatable {
    var scope: Scope
    var attempt: Int
  }
  @State private var retry = 0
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

  private var batch: PlaylistBatch? {
    if scope == .season, let source, let series = batches[.series] {
      return series.season(source.season)
    }
    return batches[scope]
  }

  private var episodic: Bool {
    guard let source else { return false }
    return source.supportsEpisodes && !source.episode.isEmpty
  }

  private var loadingBatch: Bool {
    scope != .current && episodic && batches[scope] == nil && batches[.series] == nil
  }

  private func items(in batch: PlaylistBatch?) -> [String] {
    if let batch { return batch.items(selected) }
    if loadingBatch { return [] }
    switch scope {
    case .current: return selection.current
    case .season: return selection.season
    case .series: return selection.series
    }
  }

  @State private var creating = false

  var scopeOptions: [(Scope, String)] {
    var options: [(Scope, String)] = [(.current, "本集")]
    if episodic || selection.season.count > selection.current.count {
      options.append((.season, "本季"))
    }
    options.append((.series, "整部作品"))
    return options
  }

  var body: some View {
    let batch = batch
    let items = items(in: batch)
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          if episodic || selection.series.count > selection.current.count {
            MediaChoiceGroup("加入范围", selection: $scope, options: scopeOptions)
              .onChange(of: scope) { selected = nil }
          }
          if loadingBatch {
            if batchFailed {
              MediaNotice("未能读取完整集数", .error) {
                MediaRetry { retry += 1 }
              }
            } else {
              MediaLoading("正在读取完整集数")
            }
          } else if let batch, !batch.rows.isEmpty {
            PlaylistBatchPicker(batch: batch, selected: $selected)
          } else if items.isEmpty {
            MediaNotice("当前范围内没有可加入的播放条目。", .warning)
          }
          if !items.isEmpty { destinations(items) }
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
      .mediaDismissDisabled(saving)
      .overlay { if saving { MediaLoading() } }
      .alert(result, isPresented: Binding(get: { !result.isEmpty }, set: { _ in result = "" })) {
        Button("好") { dismiss() }
      }
      .task { await store.sync() }
      .task(id: BatchLoad(scope: scope, attempt: retry)) {
        guard loadingBatch, let source else { return }
        let target = scope
        batchFailed = false
        do {
          let rows = try await EpisodeSection.index(
            for: source, season: target == .season ? source.season : nil,
            fetch: CatalogClient(store.client.address).fetch)
          guard !Task.isCancelled, scope == target else { return }
          batches[target] = PlaylistBatch(source: source, episodes: rows)
        } catch { if !Task.isCancelled { batchFailed = true } }
      }
    }.frame(minWidth: 300, minHeight: 340).mediaPanelTheme()
      #if os(iOS)
        .presentationBackground(Color(uiColor: .systemBackground))
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
      #endif
  }

  @ViewBuilder private func destinations(_ items: [String]) -> some View {
    let ids = Set(items)
    ForEach(store.data.playlists, id: \.id) { list in
      let additions = ids.subtracting(list.items).count
      Button {
        submit(list, items: items)
      } label: {
        HStack {
          PlaylistRow(store: store, list: list)
          if additions > 0 && items.count > 1 {
            Text("+\(additions)").monospacedDigit().foregroundStyle(.secondary)
              .accessibilityLabel("新增 \(additions) 项")
          }
          Image(systemName: additions == 0 ? "checkmark.circle.fill" : "plus.circle")
            .font(.title2).foregroundStyle(.tint)
            .accessibilityLabel(additions == 0 ? "已加入" : "加入")
        }
      }.buttonStyle(MediaCardButtonStyle()).disabled(additions == 0)
    }
    if creating || store.data.playlists.isEmpty {
      HStack {
        TextField("播放列表名称", text: $name).mediaField()
        Button("创建并加入") {
          var list = Playlist.new()
          list.title = name.trimmingCharacters(in: .whitespacesAndNewlines)
          submit(list, items: items)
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

  private func submit(_ list: Playlist, items: [String]) {
    guard !saving, !items.isEmpty else { return }
    saving = true
    Task {
      result = await store.addToPlaylist(list, items: items)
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
