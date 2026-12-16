import SwiftUI

struct PlaylistEditor: View {
  let store: ShelfStore
  private let title: String
  private let original: Playlist
  @Binding private var changed: Bool
  private let finish: ((Playlist?) -> Void)?
  #if os(macOS)
    @State private var lookup: [String: Clip] = [:]
    @State private var loading = true
    @State private var deleting = false
    @State private var selecting = false
    @State private var adding = false
  #endif
  @State private var draft: Playlist
  @State var clips: [Clip] = []
  @State private var marked = Set<String>()
  @Environment(\.dismiss) private var dismiss

  init(
    store: ShelfStore, list: Playlist, marked: Set<String> = [],
    changed: Binding<Bool> = .constant(false), finish: ((Playlist?) -> Void)? = nil
  ) {
    original = list
    self.finish = finish
    _changed = changed
    #if os(macOS)
      _selecting = State(initialValue: !marked.isEmpty)
    #endif
    _marked = State(initialValue: marked)
    self.store = store
    title = list.title.isEmpty ? "新建播放列表" : "编辑播放列表"
    _draft = State(initialValue: list)
  }

  var body: some View {
    #if os(macOS)
      desktop
    #else
      NavigationStack {
        fields.navigationTitle(title)
          .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
            ToolbarItem(placement: .automatic) { EditButton() }
            ToolbarItem(placement: .confirmationAction) {
              Button("保存", action: commit).disabled(!draft.valid)
            }
          }
      }.frame(minWidth: 300, minHeight: 380).mediaPanelTheme()
    #endif
  }

  private func commit() {
    let value = draft
    store.enqueue(
      .with {
        $0.action = "save"
        $0.playlist = value
      })
    Task { await store.sync() }
    exitEditor(value)
  }

  private func exitEditor(_ value: Playlist?) {
    if let finish { finish(value) } else { dismiss() }
  }

  #if os(macOS)
    private var desktop: some View {
      VStack(spacing: 0) {
        HStack(spacing: 12) {
          Text(original.title.isEmpty ? "新建播放列表" : "编辑播放列表").font(.headline)
          Spacer()
          if draft != original || original.title.isEmpty {
            Button("取消") { exitEditor(nil) }.keyboardShortcut(.cancelAction).buttonStyle(.plain)
          }
          Button("完成") {
            if draft == original { exitEditor(original) } else { commit() }
          }.keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent).disabled(!draft.valid)
        }.padding(.horizontal, 22).frame(height: 56)
        Divider()
        HStack(spacing: 20) {
          cover
          VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 5) {
              Text("名称").font(.subheadline).foregroundStyle(.secondary)
              TextField("输入播放列表名称", text: $draft.title)
                .font(.title2.weight(.semibold)).textFieldStyle(.plain)
              Divider()
            }
            VStack(alignment: .leading, spacing: 5) {
              Text("简介").font(.subheadline).foregroundStyle(.secondary)
              TextField("添加简介（可选）", text: $draft.summary, axis: .vertical)
                .lineLimit(1...2).textFieldStyle(.plain)
              Divider()
            }
            Toggle("置顶播放列表", isOn: $draft.pinned).toggleStyle(.switch).controlSize(.small)
          }
        }.padding(.horizontal, 24).padding(.vertical, 18)
        if draft.title.utf8.count > 300 || draft.summary.utf8.count > 6000 {
          Text("名称或简介过长，请缩短后再试。").foregroundStyle(.red)
        }
        HStack {
          Text("影片").font(.title3.bold())
          Text("\(draft.items.count)").foregroundStyle(.secondary).monospacedDigit()
          Spacer()
          if !marked.isEmpty {
            Button("移除所选（\(marked.count)）", role: .destructive) { remove(marked) }
              .buttonStyle(.borderless)
          }
          if !draft.items.isEmpty && !adding {
            Button(selecting ? "取消选择" : "选择") {
              selecting.toggle()
              marked.removeAll()
            }
            .buttonStyle(.borderless)
          }
          if !selecting {
            Button(adding ? "返回列表" : "添加影片", systemImage: adding ? "chevron.left" : "plus") {
              adding.toggle()
            }.buttonStyle(.borderless)
          }
        }.padding(.horizontal, 24).frame(height: 38)
        Divider().padding(.horizontal, 24)
        if adding {
          PlaylistSearch(store: store, included: Set(draft.items)) { clip in
            lookup[clip.id] = clip
            draft = draft.appending([clip.id])
          }
        } else if draft.items.isEmpty {
          ContentUnavailableView(
            "暂无影片", systemImage: "film", description: Text("点击“添加影片”搜索媒体库。"))
        } else {
          List {
            ForEach(draft.items, id: \.self) { id in
              itemRow(id, clip: lookup[id])
                .listRowSeparator(.hidden)
            }.onMove { draft.items.move(fromOffsets: $0, toOffset: $1) }
          }.listStyle(.plain).scrollContentBackground(.hidden).padding(.horizontal, 12)
        }
        if !original.title.isEmpty {
          Divider()
          HStack {
            Button("删除播放列表", systemImage: "trash", role: .destructive) { deleting = true }
              .buttonStyle(.plain).foregroundStyle(.secondary)
            Spacer()
            if !store.message.isEmpty { Text(store.message).font(.caption).lineLimit(1) }
            if let first = draft.items.compactMap({ lookup[$0] }).first(where: \.playable) {
              NavigationLink {
                PlayerScreen(
                  client: store.client, clip: first,
                  episodes: draft.items.compactMap { lookup[$0] },
                  mode: "auto", playlistID: draft.id, playMode: "next")
              } label: {
                Label("顺序播放", systemImage: "play.fill")
              }.buttonStyle(.bordered).disabled(draft != original)
            }
          }.padding(.horizontal, 22).frame(height: 50)
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .onChange(of: draft) { changed = draft != original }
      .task {
        let loaded = await store.available(original.items)
        guard !Task.isCancelled else { return }
        lookup.merge(loaded.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        loading = false
      }
      .confirmationDialog(
        "删除播放列表“\(original.title)”？", isPresented: $deleting, titleVisibility: .visible
      ) {
        Button("删除播放列表", role: .destructive) {
          store.enqueue(
            .with {
              $0.action = "delete"
              $0.playlist = original
            })
          Task { await store.sync() }
          exitEditor(nil)
        }
        Button("取消", role: .cancel) {}
      } message: {
        Text("原始视频会保留。")
      }
    }

    private var cover: some View {
      ZStack(alignment: .bottom) {
        RoundedRectangle(cornerRadius: 10).fill(.secondary.opacity(0.12))
          .overlay {
            if let clip = lookup[draft.coverID.isEmpty ? draft.items.first ?? "" : draft.coverID] {
              Thumbnail(client: store.client, clip: clip, width: 480, fill: true)
            } else {
              Image(systemName: "play.rectangle.on.rectangle").font(.largeTitle).foregroundStyle(
                .secondary)
            }
          }
        if !draft.items.isEmpty {
          Menu {
            Button("跟随第一项") { draft.coverID = "" }
            ForEach(draft.items, id: \.self) { id in
              if let clip = lookup[id] {
                Button(clip.display) { draft.coverID = id }
              }
            }
          } label: {
            Label("换封面", systemImage: "photo").font(.callout).foregroundStyle(.white)
              .frame(maxWidth: .infinity, minHeight: 28).background(.black.opacity(0.72))
          }.menuStyle(.borderlessButton).menuIndicator(.hidden)
        }
      }.frame(width: 96, height: 144).clipShape(.rect(cornerRadius: 10))
    }

    private func itemRow(_ id: String, clip: Clip?) -> some View {
      HStack(spacing: 12) {
        if selecting {
          Button {
            if !marked.insert(id).inserted { marked.remove(id) }
          } label: {
            Image(systemName: marked.contains(id) ? "checkmark.circle.fill" : "circle")
          }.buttonStyle(.plain).accessibilityLabel(marked.contains(id) ? "取消选择" : "选择影片")
        } else {
          Image(systemName: "line.3.horizontal").foregroundStyle(.secondary).help("拖动排序")
        }
        Rectangle().fill(.secondary.opacity(0.12)).frame(width: 88, height: 50)
          .overlay { if let clip { CinemaImage(client: store.client, item: clip, width: 320) } }
          .clipShape(.rect(cornerRadius: 7))
        VStack(alignment: .leading, spacing: 4) {
          if let clip {
            Text(
              clip.series.isEmpty ? (clip.title.isEmpty ? clip.display : clip.title) : clip.series
            )
            .font(.body.weight(.medium)).lineLimit(2)
            Text(draft.subtitle(clip)).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
          } else {
            Text(loading ? "正在加载…" : "影片不可用").foregroundStyle(.secondary)
          }
        }
        Spacer(minLength: 0)
        Menu {
          Button("上移", systemImage: "arrow.up") { draft.shift(id, by: -1) }.disabled(
            id == draft.items.first)
          Button("下移", systemImage: "arrow.down") { draft.shift(id, by: 1) }.disabled(
            id == draft.items.last)
          Button("设为封面", systemImage: "photo") { draft.coverID = id }.disabled(clip == nil)
        } label: {
          Image(systemName: "ellipsis").frame(width: 24, height: 28)
        }
        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("影片选项")
        Button("移除影片", systemImage: "minus.circle") { remove([id]) }
          .buttonStyle(.plain).labelStyle(.iconOnly).foregroundStyle(.secondary).help("从播放列表移除")
      }.padding(.vertical, 7).contentShape(Rectangle())
    }

    private func remove(_ ids: Set<String>) {
      var removed = ids
      draft.removeSelection(&removed, clips: &clips)
      marked.subtract(ids)
      if draft.items.isEmpty { selecting = false }
    }
  #endif

  #if os(iOS)
    private var fields: some View {
      List {
        Section {
          TextField("播放列表名称", text: $draft.title)
          TextField("简介", text: $draft.summary, axis: .vertical)
          Toggle("置顶播放列表", isOn: $draft.pinned)
          Picker("封面", selection: $draft.coverID) {
            Text("第一项").tag("")
            ForEach(clips, id: \.id) { Text($0.display).tag($0.id) }
          }
        }
        if !draft.items.isEmpty {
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
        }
      }.task {
        let loaded = await store.available(draft.items)
        let remaining = Set(draft.items)
        clips = loaded.filter { remaining.contains($0.id) }
      }
    }
  #endif
}

extension Playlist {
  mutating func shift(_ id: String, by step: Int) {
    guard let index = items.firstIndex(of: id), items.indices.contains(index + step) else { return }
    items.swapAt(index, index + step)
  }

  mutating func removeSelection(_ marked: inout Set<String>, clips: inout [Clip]) {
    items.removeAll { marked.contains($0) }
    clips.removeAll { marked.contains($0.id) }
    if marked.contains(currentID) { currentID = "" }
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
  var onDelete: (() -> Void)? = nil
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
              #if os(macOS)
                PlaylistManagement(
                  store: store, list: list, download: downloadAction(list),
                  onDelete: closeAfterDelete)
              #endif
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
              } label: {
                action("随机播放", icon: "shuffle")
              }
              NavigationLink {
                player(current, mode: "loop")
              } label: {
                action("循环播放", icon: "repeat")
              }
            }.buttonStyle(.plain)
          }
          if loading {
            ProgressView().frame(maxWidth: .infinity)
          } else if list.items.isEmpty {
            ContentUnavailableView(
              "暂无影片", systemImage: "film",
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
                  Text(
                    item.series.isEmpty
                      ? (item.title.isEmpty ? item.display : item.title) : item.series
                  )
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
        .toolbar {
          ToolbarItem(placement: .primaryAction) {
            PlaylistManagement(
              store: store, list: list, download: downloadAction(list), onDelete: closeAfterDelete)
          }
        }
      #endif
      .task(id: list.items) {
        loading = true
        let available = await store.available(list.items)
        guard !Task.isCancelled else { return }
        let lookup = Dictionary(available.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        clips = list.items.compactMap { lookup[$0] }
        loading = false
      }
    } else {
      Text("播放列表已删除")
    }
  }

  private func closeAfterDelete() {
    if let onDelete { onDelete() } else { dismiss() }
  }

  private func downloadAction(_ list: Playlist) -> (() -> Void)? {
    guard clips.contains(where: \.playable) else { return nil }
    return { download(list) }
  }

  private func action(_ title: String, icon: String) -> some View {
    Label(title, systemImage: icon).labelStyle(.iconOnly).font(.headline)
      .frame(width: 48, height: 48).background(.secondary.opacity(0.14), in: Circle())
  }

  private func player(_ item: Clip, mode: String) -> some View {
    PlayerScreen(
      client: store.client, clip: item, episodes: clips, mode: "auto",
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
    let episode =
      item.episode.isEmpty ? String(item.detail("date").prefix(4)) : "第 \(item.episode) 集"
    return [season, episode, item.shelfQuality].filter { !$0.isEmpty }.joined(separator: " · ")
  }
}

struct PlaylistManagement: View {
  let store: ShelfStore
  let list: Playlist
  var download: (() -> Void)? = nil
  var onDelete: (() -> Void)? = nil
  @State private var editing = false
  @State private var deleting = false

  var body: some View {
    Menu {
      Button("编辑播放列表", systemImage: "pencil") { editing = true }
      if let download {
        Button("全部下载", systemImage: "arrow.down.circle", action: download)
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
    .sheet(isPresented: $editing) {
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

#if os(macOS)
  private struct PlaylistSearch: View {
    let store: ShelfStore
    let included: Set<String>
    let add: (Clip) -> Void
    @State private var term = ""
    @State private var pages = CatalogPages()
    @State private var busy = false
    @State private var failed = false
    @FocusState private var focused: Bool

    var body: some View {
      VStack(spacing: 8) {
        HStack {
          Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
          TextField("搜索电影或剧集", text: $term).textFieldStyle(.plain).focused($focused)
          if busy { ProgressView().controlSize(.small) }
        }.padding(9).background(.primary.opacity(0.06), in: .rect(cornerRadius: 8))
          .padding(.horizontal, 22).padding(.top, 8)
        List {
          ForEach(pages.items, id: \.id) { clip in
            let added = included.contains(clip.id)
            HStack(spacing: 12) {
              CinemaImage(client: store.client, item: clip, width: 320)
                .frame(width: 74, height: 42).clipShape(.rect(cornerRadius: 6))
              Text(clip.display).lineLimit(2).help(clip.display)
              Spacer()
              Button(added ? "已添加" : "添加", systemImage: added ? "checkmark" : "plus") {
                add(clip)
              }.buttonStyle(.borderless).disabled(added || included.count >= 5000)
            }.padding(.vertical, 4)
          }
          if failed {
            Button("加载失败，重试") { Task { await fetch(term, after: pages.next) } }
          } else if !pages.next.isEmpty {
            let cursor = pages.next
            ProgressView().controlSize(.small).frame(maxWidth: .infinity)
              .task(id: cursor) { await fetch(term, after: cursor) }
          } else if !busy && pages.items.isEmpty
            && !term.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
          {
            Text("没有匹配的影片").foregroundStyle(.secondary)
          }
        }.listStyle(.plain).scrollContentBackground(.hidden).padding(.horizontal, 14)
      }
      .onAppear { focused = true }
      .task(id: term) {
        pages = CatalogPages()
        failed = false
        busy = false
        guard !term.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        await fetch(term, after: "")
      }
    }

    private func fetch(_ text: String, after cursor: String) async {
      busy = true
      failed = false
      defer { if term == text && !Task.isCancelled { busy = false } }
      do {
        if cursor.isEmpty { try await Task.sleep(for: .milliseconds(250)) }
        let query = CatalogQuery(
          library: "", search: text.trimmingCharacters(in: .whitespacesAndNewlines), filter: "",
          allLibraries: true)
        let page = try await StatusClient.client(store.client.address).catalog(
          request: query.request(after: cursor)
        ).result.get()
        guard !Task.isCancelled, term == text else { return }
        if cursor.isEmpty { pages.receive(page) } else { pages.append(page, after: cursor) }
      } catch {
        if !Task.isCancelled && term == text { failed = true }
      }
    }
  }
#endif
