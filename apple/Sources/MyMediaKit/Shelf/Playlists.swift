import SwiftUI

struct PlaylistEditor: View {
  let store: ShelfStore
  @State private var draft: Playlist
  @State var clips: [Clip] = []
  @State private var marked = Set<String>()
  @Environment(\.dismiss) private var dismiss

  init(store: ShelfStore, list: Playlist, marked: Set<String> = []) {
    _marked = State(initialValue: marked)
    self.store = store
    _draft = State(initialValue: list)
  }

  var body: some View {
    NavigationStack {
      List {
        Section {
          TextField("片单名称", text: $draft.title)
          TextField("简介", text: $draft.summary, axis: .vertical)
          #if os(iOS)
            Toggle("置顶播放列表", isOn: $draft.pinned)
          #else
            Toggle("固定到首页", isOn: $draft.pinned)
          #endif
          Picker("封面", selection: $draft.coverID) {
            Text("第一项").tag("")
            ForEach(clips, id: \.id) { Text($0.display).tag($0.id) }
          }
        }
        Section("拖动排序，点选后批量移除") {
          ForEach(draft.items, id: \.self) { id in
            Button {
              if !marked.insert(id).inserted { marked.remove(id) }
            } label: {
              Label(
                clips.first(where: { $0.id == id })?.display ?? id,
                systemImage: marked.contains(id) ? "checkmark.circle.fill" : "circle")
            }
          }.onMove { indices, target in draft.items.move(fromOffsets: indices, toOffset: target) }
          if !marked.isEmpty {
            Button("移除所选（\(marked.count)）", role: .destructive) {
              draft.removeSelection(&marked, clips: &clips)
            }
          }
        }
      }.navigationTitle("编辑播放列表")
        .toolbar {
          ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
          #if os(iOS)
            ToolbarItem(placement: .automatic) { EditButton() }
          #endif
          ToolbarItem(placement: .confirmationAction) {
            Button("保存") {
              let value = draft
              Task { await store.change("save", list: value) }
              dismiss()
            }.disabled(!draft.valid)
          }
        }
        .task { clips = await store.available(draft.items) }
    }.frame(minWidth: 300, minHeight: 380)
  }
}

extension Playlist {
  mutating func removeSelection(_ marked: inout Set<String>, clips: inout [Clip]) {
    items.removeAll { marked.contains($0) }
    clips.removeAll { marked.contains($0.id) }
    if marked.contains(coverID) { coverID = "" }
    marked = []
  }

  static func new(_ ids: [String] = []) -> Self {
    var list = Self()
    list.id = UUID().uuidString.lowercased()
    list.items = ids
    return list
  }
  var valid: Bool {
    !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && !title.contains("\0") && !summary.contains("\0") && title.utf8.count <= 300
      && summary.utf8.count <= 6000 && items.count <= 5000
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
    guard let store = DownloadStore.shared else { return [] }
    return ids.compactMap { id in
      guard let copy = try? store.lookup(client.address, item: id), store.localFile(copy) != nil
      else { return nil }
      return copy.clip
    }
  }
}

struct PlaylistView: View {
  let store: ShelfStore
  let id: String
  @State var clips: [Clip] = []
  @State private var editing = false
  @State private var deleting = false
  @State private var status = ""
  @State private var loading = true
  @Environment(\.dismiss) private var dismiss
  @Environment(\.colorScheme) private var scheme

  var body: some View {
    if let list = store.data.playlists.first(where: { $0.id == id }) {
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 18) {
          HStack(spacing: 18) {
            if let cover = clips.first(where: { $0.id == list.coverID }) ?? clips.first {
              PosterCover(client: store.client, clip: cover).frame(width: 109)
            }
            VStack(alignment: .leading, spacing: 8) {
              Text(list.title).font(.title.bold()).lineLimit(3)
              Text("\(list.items.count) 项").font(.subheadline).foregroundStyle(.secondary)
              if !list.summary.isEmpty { Text(list.summary).font(.subheadline) }
            }
          }
          if !status.isEmpty { Text(status).foregroundStyle(.secondary) }
          if let current = clips.first(where: { $0.id == list.currentID && $0.playable })
            ?? clips.first(where: \.playable)
          {
            HStack(spacing: 12) {
              NavigationLink {
                player(current, mode: "next")
              } label: {
                Label(list.currentID.isEmpty ? "顺序播放" : "继续播放", systemImage: "play.fill")
                  .font(.headline).frame(maxWidth: .infinity, minHeight: 48)
                  .foregroundStyle(scheme == .dark ? Color.black : .white)
                  .background(Cinema.tint(scheme), in: Capsule())
              }
              NavigationLink {
                player(clips.filter(\.playable).randomElement() ?? current, mode: "shuffle")
              } label: { action("随机播放", icon: "shuffle") }
              NavigationLink {
                player(current, mode: "loop")
              } label: { action("循环播放", icon: "repeat") }
            }.buttonStyle(.plain)
          }
          if loading {
            ProgressView().frame(maxWidth: .infinity)
          } else if list.items.isEmpty {
            ContentUnavailableView("暂无影片", systemImage: "film",
              description: Text("在影片详情页点“加入播放列表”即可添加。"))
          } else if clips.count < list.items.count {
            Text("部分条目不可用或尚未下载。").foregroundStyle(.secondary)
          }
          ForEach(clips, id: \.id) { item in
            NavigationLink {
              player(item, mode: "next")
            } label: {
              HStack(spacing: 13) {
                CinemaImage(client: store.client, item: item, width: 320)
                  .frame(width: 104, height: 62).clipShape(.rect(cornerRadius: 10))
                VStack(alignment: .leading, spacing: 5) {
                  Text(item.series.isEmpty ? (item.title.isEmpty ? item.display : item.title) : item.series)
                    .font(.subheadline.weight(.semibold)).lineLimit(2)
                  Text(list.subtitle(item)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 0)
                Image(systemName: item.playable ? "play.fill" : "icloud.slash")
                  .font(.footnote).foregroundStyle(.secondary)
              }.contentShape(Rectangle())
            }.buttonStyle(.plain).disabled(!item.playable)
          }
        }.padding(Cinema.inset)
      }
      .background { Wallpaper() }
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .primaryAction) {
          Menu("播放列表选项", systemImage: "ellipsis") {
            Button("编辑播放列表", systemImage: "pencil") { editing = true }
            Button("全部下载", systemImage: "arrow.down.circle") { download(list) }
              .disabled(!clips.contains(where: \.playable))
            Button("删除播放列表", systemImage: "trash", role: .destructive) { deleting = true }
          }
        }
      }
      .task(id: list.items) {
        loading = true
        let available = await store.available(list.items)
        guard !Task.isCancelled else { return }
        let lookup = Dictionary(available.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        clips = list.items.compactMap { lookup[$0] }
        loading = false
      }
      .sheet(isPresented: $editing) { PlaylistEditor(store: store, list: list) }
      .confirmationDialog("删除播放列表？原始文件不受影响。", isPresented: $deleting) {
        Button("删除", role: .destructive) {
          dismiss()
          Task { await store.change("delete", list: list) }
        }
      }
    } else {
      Text("播放列表已删除")
    }
  }

  private func action(_ title: String, icon: String) -> some View {
    Label(title, systemImage: icon).labelStyle(.iconOnly).font(.headline)
      .frame(width: 48, height: 48).background(.secondary.opacity(0.14), in: Circle())
  }

  private func player(_ item: Clip, mode: String) -> some View {
    PlayerScreen(client: store.client, clip: item, episodes: clips, mode: "auto",
      playlistID: id, playMode: mode)
  }

  private func download(_ list: Playlist) {
    guard let downloads = DownloadStore.shared else {
      status = "无法打开本机下载，请检查可用空间。"
      return
    }
    downloads.enqueue(clips, server: store.client.address)
    status = "请在本机下载中查看进度。"
    let unavailable = list.items.count - clips.filter(\.playable).count
    if unavailable > 0 { status += "其中 \(unavailable) 项不可用。" }
    if !downloads.message.isEmpty { status += downloads.message }
  }
}

extension Playlist {
  func subtitle(_ item: Clip) -> String {
    let season = item.season.isEmpty ? "" : (item.season == "0" ? "特别篇" : "第 \(item.season) 季")
    let episode = item.episode.isEmpty ? String(item.detail("date").prefix(4)) : "第 \(item.episode) 集"
    return [season, episode, item.shelfQuality].filter { !$0.isEmpty }.joined(separator: " · ")
  }
}
