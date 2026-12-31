import MyMediaUI
import SwiftUI

extension Playlist {
  mutating func shift(_ id: String, by step: Int) {
    guard let index = items.firstIndex(of: id), items.indices.contains(index + step) else { return }
    items.swapAt(index, index + step)
  }

  @discardableResult mutating func addPlayable(_ clip: Clip) -> Bool {
    guard clip.playable, !clip.id.isEmpty, items.count < Self.itemLimit,
      !items.contains(clip.id)
    else { return false }
    items.append(clip.id)
    return true
  }

  mutating func removeItems(_ ids: Set<String>) {
    items.removeAll { ids.contains($0) }
    if ids.contains(currentID) { currentID = "" }
    if ids.contains(coverID) { coverID = "" }
  }

  mutating func removeSelection(_ marked: inout Set<String>, clips: inout [Clip]) {
    removeItems(marked)
    clips.removeAll { marked.contains($0.id) }
    marked = []
  }

  static func new(_ ids: [String] = []) -> Self {
    var list = Self()
    list.id = UUID().uuidString.lowercased()
    list.items = ids
    return list
  }

  static var itemLimit: Int { 5000 }

  var valid: Bool {
    !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && !title.contains("\0") && !summary.contains("\0") && title.utf8.count <= 300
      && summary.utf8.count <= 6000 && items.count <= Self.itemLimit
  }
  func appending(_ ids: [String]) -> Self {
    var copy = self
    var seen = Set(items)
    copy.items += ids.filter { seen.insert($0).inserted }
    return copy
  }
}

extension ShelfStore {
  func available(_ ids: [String]) async -> [Clip] {
    if let clips = try? await client.clips(ids) { return clips }
    return downloadedClips(ids)
  }

  func downloadedClips(_ ids: [String]) -> [Clip] {
    guard let store = DownloadStore.shared else { return [] }
    return ids.compactMap { id in
      guard let copy = try? store.lookup(client.address, item: id), store.localFile(copy) != nil
      else { return nil }
      return copy.playbackClip
    }
  }
}

struct PlaylistView: View {
  let store: ShelfStore
  let id: String
  @State var clips: [Clip] = []
  var onDelete: (() -> Void)?
  @State private var loading = true

  var body: some View {
    if let list = store.data.playlists.first(where: { $0.id == id }) {
      PlaylistDetail(
        store: store, list: list, clips: clips, loading: loading, onDelete: onDelete
      ).id(list.id)
        .task(id: store.viewingTask(list.items)) {
          loading = clips.isEmpty
          // A remote player can switch entries without changing the list membership.
          await store.loadHome()
          guard !Task.isCancelled else { return }
          let available = await store.available(list.items)
          guard !Task.isCancelled else { return }
          let lookup = Dictionary(
            available.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
          clips = list.items.compactMap { lookup[$0] }
          loading = false
        }
    } else {
      Text("播放列表已删除")
    }
  }
}

struct PlaylistDetail: View {
  let store: ShelfStore
  let list: Playlist
  let clips: [Clip]
  let loading: Bool
  var onDelete: (() -> Void)?
  @State private var status: (text: String, kind: MediaNoticeKind)?
  @State var filter = PlaylistFilter()
  #if os(iOS)
    @State private var playback = ShelfPlayback()
  #endif
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 18) {
        HStack(spacing: 18) {
          if let cover = clips.first(where: { $0.id == list.coverID }) ?? clips.first {
            PosterCover(client: store.client, clip: cover).frame(width: 109)
          }
          VStack(alignment: .leading, spacing: 8) {
            Text(list.title).font(.title.bold()).lineLimit(3)
            #if os(macOS)
              PlaylistManagement(
                store: store, list: list, download: downloadAction,
                onDelete: closeAfterDelete)
            #endif
            Text("\(list.items.count) 项").font(.subheadline).foregroundStyle(.secondary)
            if !list.summary.isEmpty { Text(list.summary).font(.subheadline) }
          }
        }
        if let status { MediaNotice(status.text, status.kind) }
        if loading {
          MediaLoading().frame(maxWidth: .infinity)
        } else if list.items.isEmpty {
          MediaEmptyState(
            "暂无影片", systemImage: "film",
            description: Text("在影片详情页点“加入播放列表”即可添加。"))
        } else if clips.count < list.items.count {
          MediaInlineState("部分条目不可用或尚未下载。", icon: "exclamationmark.circle").foregroundStyle(
            .secondary)
        }
        if !clips.isEmpty {
          PlaylistFilters(filter: $filter)
          entries(filter.results(clips, list: list))
        }
      }.padding(Cinema.inset)
    }
    .background { Wallpaper() }
    #if os(iOS)
      .scrollDismissesKeyboard(.immediately)
      // A progress update can move the launching row out of the current filter.
      .fullScreenCover(item: $playback.selection) { selection in
        player(selection.clip, queue: selection.localQueue ?? [selection.clip])
      }
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .primaryAction) {
          PlaylistManagement(
            store: store, list: list, download: downloadAction, onDelete: closeAfterDelete)
        }
      }
    #endif
  }

  private func closeAfterDelete() {
    if let onDelete { onDelete() } else { dismiss() }
  }

  private var downloadAction: (() -> Void)? {
    guard clips.contains(where: \.playable) else { return nil }
    return download
  }

  @ViewBuilder private func entries(_ results: PlaylistFilter.Results) -> some View {
    if let start = results.start {
      playButton(start, queue: results.queue) {
        MediaPlayLabel(results.playTitle)
      }
    } else if results.rows.isEmpty {
      MediaEmptyState("没有匹配的影片", systemImage: "magnifyingglass") {
        Button("清除筛选") { filter = PlaylistFilter() }
      }
    } else {
      MediaInlineState("这些影片暂时无法播放", icon: "icloud.slash")
    }
    ForEach(results.rows, id: \.id) { item in
      playButton(item, queue: results.queue) {
        HStack(spacing: 13) {
          CinemaImage(client: store.client, item: item, width: 320)
            .frame(width: 104, height: 62).clipShape(.rect(cornerRadius: 10))
          VStack(alignment: .leading, spacing: 5) {
            Text(
              item.series.isEmpty
                ? (item.title.isEmpty ? item.display : item.title) : item.series
            )
            .font(.subheadline.weight(.semibold)).lineLimit(2)
            let episode = item.detail("episodeTitle")
            if !episode.isEmpty { Text(episode).font(.caption).lineLimit(2) }
            Text(list.subtitle(item)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
          }
          Spacer(minLength: 0)
          Image(systemName: item.playable ? "play.fill" : "icloud.slash")
            .font(.footnote).foregroundStyle(.secondary)
        }.contentShape(Rectangle())
      }.disabled(!item.playable)
    }
  }

  @ViewBuilder private func playButton<Label: View>(
    _ item: Clip, queue: [Clip], @ViewBuilder label: @escaping () -> Label
  ) -> some View {
    #if os(iOS)
      Button {
        playback.present(item, localQueue: queue)
      } label: {
        label()
      }
      .buttonStyle(MediaCardButtonStyle())
    #else
      PlaybackLink {
        player(item, queue: queue)
      } label: {
        label()
      }
      .buttonStyle(MediaCardButtonStyle())
    #endif
  }

  func player(_ item: Clip, queue: [Clip]) -> PlayerScreen {
    PlayerScreen(
      client: store.client, clip: item, episodes: queue, mode: "auto",
      playlistID: list.id)
  }

  private func download() {
    guard let downloads = DownloadStore.shared else {
      status = ("无法打开本机下载，请检查可用空间。", .error)
      return
    }
    downloads.enqueue(clips, server: store.client.address)
    var message = "请在本机下载中查看进度。"
    let unavailable = list.items.count - clips.filter(\.playable).count
    if unavailable > 0 { message += "其中 \(unavailable) 项不可用。" }
    if !downloads.message.isEmpty { message += downloads.message }
    status = (message, unavailable > 0 || !downloads.message.isEmpty ? .warning : .info)
  }
}

extension Playlist {
  func playTitle(_ item: Clip) -> String {
    if !item.shelfTime.isEmpty { return "继续播放 · " + item.shelfTime }
    return currentID == item.id && !item.progress.watched ? "继续播放" : "播放"
  }

  func subtitle(_ item: Clip) -> String {
    let season = item.season.isEmpty ? "" : (item.season == "0" ? "特别篇" : "第 \(item.season) 季")
    let episode =
      item.episode.isEmpty ? String(item.detail("date").prefix(4)) : "第 \(item.episode) 集"
    return [season, episode, item.progress.watched ? "已看" : item.shelfTime, item.shelfQuality]
      .filter { !$0.isEmpty }.joined(separator: " · ")
  }
}

struct PlaylistManagement: View {
  let store: ShelfStore
  let list: Playlist
  var download: (() -> Void)?
  var onDelete: (() -> Void)?
  @State private var editing = false
  @State private var deleting = false

  var body: some View {
    Menu {
      Button("编辑播放列表", systemImage: "pencil") { editing = true }
      if let download {
        Button("下载整个播放列表", systemImage: "arrow.down.circle", action: download)
      }
      Divider()
      Button("删除播放列表", systemImage: "trash", role: .destructive) { deleting = true }
    } label: {
      #if os(macOS)
        Label("管理", systemImage: "slider.horizontal.3").labelStyle(.titleAndIcon)
      #else
        Label("播放列表选项", systemImage: "ellipsis")
      #endif
    }
    .fixedSize()
    .accessibilityLabel("管理播放列表“\(list.title)”")
    .mediaSheet(isPresented: $editing) {
      #if os(macOS)
        PlaylistLibrary(store: store, initialID: list.id)
      #else
        PlaylistEditor(store: store, list: list)
      #endif
    }
    .confirmationDialog("删除播放列表“\(list.title)”？", isPresented: $deleting, titleVisibility: .visible)
    {
      Button("删除播放列表", role: .destructive) {
        onDelete?()
        Task { await store.change("delete", list: list) }
      }
      Button("取消", role: .cancel) {}
    } message: {
      Text("只删除播放列表，保留所有原始视频。")
    }
  }
}

extension Playlist {
  func merging(base: Playlist, remote: Playlist) -> Playlist? {
    func combine<Value: Equatable>(_ path: KeyPath<Playlist, Value>) -> Value? {
      let before = base[keyPath: path]
      let ours = self[keyPath: path]
      let theirs = remote[keyPath: path]
      if ours == before { return theirs }
      return theirs == before || ours == theirs ? ours : nil
    }
    guard let title = combine(\.title), let summary = combine(\.summary),
      let cover = combine(\.coverID), let pinned = combine(\.pinned)
    else { return nil }
    var merged = remote
    merged.title = title
    merged.summary = summary
    merged.coverID = cover
    merged.pinned = pinned
    if let combined = combine(\.items) {
      merged.items = combined
    } else if items.starts(with: base.items), remote.items.starts(with: base.items) {
      merged = merged.appending(Array(items.dropFirst(base.items.count)))
    } else {
      return nil
    }
    guard merged.valid, cover.isEmpty || merged.items.contains(cover) else { return nil }
    if !merged.items.contains(merged.currentID) { merged.currentID = "" }
    return merged
  }
}
