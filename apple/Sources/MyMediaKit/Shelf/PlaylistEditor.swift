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

}

extension PlaylistEditor {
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

#if os(macOS)
  struct PlaylistSearch: View {
    let store: ShelfStore
    let included: Set<String>
    let add: (Clip) -> Void
    @State var term = ""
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
