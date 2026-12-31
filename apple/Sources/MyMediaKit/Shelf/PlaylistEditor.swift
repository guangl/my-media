import MyMediaAPI
import MyMediaUI
import SwiftUI

struct PlaylistEditor: View {
  let store: ShelfStore
  private let title: String
  private let original: Playlist
  @Binding private var changed: Bool
  private let finish: ((Playlist?) -> Void)?
  #if os(macOS)
    @State private var deleting = false
    @State private var selecting = false
  #endif
  @State private var lookup: [String: Clip] = [:]
  @State private var loading = true
  @State private var adding = false
  @State private var order = PlaylistOrder()
  @State private var draft: Playlist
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
      desktop.task { await load() }
    #else
      NavigationStack {
        fields.navigationTitle(title)
          .navigationBarTitleDisplayMode(.inline)
          .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
            ToolbarItem(placement: .automatic) { EditButton() }
            ToolbarItem(placement: .confirmationAction) {
              Button("保存", action: commit).disabled(!draft.valid)
            }
          }
      }.frame(minWidth: 300, minHeight: 380).mediaPanelTheme()
        .task { await load() }
        .mediaSheet(isPresented: $adding) {
          NavigationStack {
            search.navigationTitle("添加影片")
              .navigationBarTitleDisplayMode(.inline)
              .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                  Button("完成") { adding = false }
                }
              }
          }
        }
    #endif
  }

  private func load() async {
    let loaded = await store.available(original.items)
    guard !Task.isCancelled else { return }
    let remaining = Set(draft.items)
    lookup.merge(
      loaded.lazy.filter { remaining.contains($0.id) }.map { ($0.id, $0) },
      uniquingKeysWith: { first, _ in first })
    loading = false
  }

  private var search: some View {
    PlaylistSearch(store: store, included: Set(draft.items)) { clip in
      if draft.addPlayable(clip) { lookup[clip.id] = clip }
    }
  }

  private var orderMenu: some View {
    Menu {
      Section {
        Button("按片名和季集排序", systemImage: "textformat.abc") {
          order.apply(.title, to: &draft, clips: lookup)
        }
        Button("未看优先", systemImage: "eye.slash") {
          order.apply(.unwatched, to: &draft, clips: lookup)
        }
      } header: {
        Text(loading ? "正在加载影片…" : "仅调整已加载的影片")
      }.disabled(loading || lookup.count < 2)
      Button("反转顺序", systemImage: "arrow.up.arrow.down") {
        order.apply(.reverse, to: &draft, clips: lookup)
      }
      Divider()
      Button("撤销上次排序", systemImage: "arrow.uturn.backward") {
        order.undo(in: &draft)
      }.disabled(order.previous == nil)
      if original.items.count > 1 {
        Button("恢复原有影片顺序", systemImage: "arrow.counterclockwise") {
          order.apply(.original(original.items), to: &draft, clips: lookup)
        }.disabled(original.items == draft.items)
      }
    } label: {
      Label("整理顺序", systemImage: "arrow.up.arrow.down")
    }
    .fixedSize()
    #if os(macOS)
      .menuStyle(.borderlessButton).menuIndicator(.hidden).help("整理顺序")
    #endif
  }

  private func move(_ indices: IndexSet, _ target: Int) {
    order.change(&draft) { $0.items.move(fromOffsets: indices, toOffset: target) }
  }

  private func remove(_ ids: Set<String>) {
    draft.removeItems(ids)
    marked.subtract(ids)
    lookup = lookup.filter { !ids.contains($0.key) }
    #if os(macOS)
      if draft.items.isEmpty { selecting = false }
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
  @ViewBuilder private var lengthWarning: some View {
    if draft.title.utf8.count > 300 || draft.summary.utf8.count > 6000 {
      MediaNotice("名称或简介过长，请缩短后再试。", .error)
    }
  }

  #if os(macOS)
    private var desktop: some View {
      VStack(spacing: 0) {
        HStack(spacing: 12) {
          Text(original.title.isEmpty ? "新建播放列表" : "编辑播放列表").font(.headline)
          Spacer()
          if draft != original || original.title.isEmpty {
            Button("取消") { exitEditor(nil) }.keyboardShortcut(.cancelAction).buttonStyle(
              MediaButtonStyle())
          }
          Button("完成") {
            if draft == original { exitEditor(original) } else { commit() }
          }.keyboardShortcut(.defaultAction).buttonStyle(MediaButtonStyle(.primary)).disabled(
            !draft.valid)
        }.padding(.horizontal, 22).frame(height: 56)
        Divider()
        HStack(spacing: 20) {
          cover
          VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 5) {
              Text("名称").font(.subheadline).foregroundStyle(.secondary)
              TextField("输入播放列表名称", text: $draft.title)
                .font(.title2.weight(.semibold)).mediaField()
            }
            VStack(alignment: .leading, spacing: 5) {
              Text("简介").font(.subheadline).foregroundStyle(.secondary)
              TextField("添加简介（可选）", text: $draft.summary, axis: .vertical)
                .lineLimit(1...2).mediaField()
            }
            Toggle("置顶播放列表", isOn: $draft.pinned).toggleStyle(MediaSwitchStyle()).controlSize(
              .small)
          }
        }.padding(.horizontal, 24).padding(.vertical, 18)
        lengthWarning.padding(.horizontal, 22)
        HStack {
          Text("影片").font(.title3.bold())
          Text("\(draft.items.count)").foregroundStyle(.secondary).monospacedDigit()
          Spacer()
          if !marked.isEmpty {
            Button("移除所选（\(marked.count)）", role: .destructive) { remove(marked) }
              .buttonStyle(MediaButtonStyle(.inline))
          }
          if draft.items.count > 1 && !adding && !selecting { orderMenu }
          if !draft.items.isEmpty && !adding {
            Button(selecting ? "取消选择" : "选择") {
              selecting.toggle()
              marked.removeAll()
            }
            .buttonStyle(MediaButtonStyle(.inline))
          }
          if !selecting {
            Button(adding ? "返回列表" : "添加影片", systemImage: adding ? "chevron.left" : "plus") {
              adding.toggle()
            }.buttonStyle(MediaButtonStyle(.inline))
          }
        }.padding(.horizontal, 24).frame(height: 38)
        Divider().padding(.horizontal, 24)
        if adding {
          search
        } else if draft.items.isEmpty {
          MediaEmptyState(
            "暂无影片", systemImage: "film", description: Text("点击“添加影片”搜索媒体库。"))
        } else {
          List {
            ForEach(draft.items, id: \.self) { id in
              itemRow(id, clip: lookup[id])
                .listRowSeparator(.hidden)
            }.onMove(perform: move)
          }.listStyle(.plain).scrollContentBackground(.hidden).padding(.horizontal, 12)
        }
        if !original.title.isEmpty {
          if !store.message.isEmpty { ShelfSyncNotice(store: store).padding(.horizontal, 22) }
          Divider()
          HStack {
            Button("删除播放列表", systemImage: "trash", role: .destructive) { deleting = true }
              .buttonStyle(MediaButtonStyle(.inline))
            Spacer()
            if let first = draft.items.compactMap({ lookup[$0] }).first(where: \.playable) {
              PlaybackLink {
                PlayerScreen(
                  client: store.client, clip: first,
                  episodes: draft.items.compactMap { lookup[$0] },
                  mode: "auto", playlistID: draft.id)
              } label: {
                Label("顺序播放", systemImage: "play.fill")
              }.buttonStyle(MediaButtonStyle()).disabled(draft != original)
            }
          }.padding(.horizontal, 22).frame(height: 50)
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .onChange(of: draft) { changed = draft != original }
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
          Toggle(clip?.display ?? "选择影片", isOn: $marked.mediaChecked([id]))
            .labelsHidden().toggleStyle(MediaCheckboxStyle())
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
          Button("上移", systemImage: "arrow.up") {
            order.change(&draft) { $0.shift(id, by: -1) }
          }.disabled(id == draft.items.first)
          Button("下移", systemImage: "arrow.down") {
            order.change(&draft) { $0.shift(id, by: 1) }
          }.disabled(id == draft.items.last)
          Button("设为封面", systemImage: "photo") { draft.coverID = id }.disabled(clip == nil)
        } label: {
          Image(systemName: "ellipsis").frame(width: 24, height: 28)
        }
        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("影片选项")
        Button("移除影片", systemImage: "minus.circle") { remove([id]) }
          .buttonStyle(MediaCardButtonStyle()).labelStyle(.iconOnly).foregroundStyle(.secondary)
          .help("从播放列表移除")
      }.padding(.vertical, 7).contentShape(Rectangle())
    }
  #endif

  #if os(iOS)
    private var fields: some View {
      List {
        Section {
          TextField("播放列表名称", text: $draft.title).mediaField()
          TextField("简介", text: $draft.summary, axis: .vertical).mediaField()
          lengthWarning
          Toggle("置顶播放列表", isOn: $draft.pinned).toggleStyle(MediaSwitchStyle())
          Picker("封面", selection: $draft.coverID) {
            Text("跟随第一项").tag("")
            ForEach(draft.items, id: \.self) { id in
              if let clip = lookup[id] {
                Text(clip.display).tag(id)
              } else if id == draft.coverID {
                Text(loading ? "正在加载…" : "影片不可用").tag(id)
              }
            }
          }
        }
        Section {
          HStack {
            Button("添加影片", systemImage: "plus") { adding = true }
              .buttonStyle(MediaButtonStyle(.inline))
            Spacer()
            if draft.items.count > 1 { orderMenu }
          }
        }
        if !draft.items.isEmpty {
          Section("拖动排序，点选后批量移除") {
            ForEach(draft.items, id: \.self) { id in
              Toggle(isOn: $marked.mediaChecked([id])) {
                VStack(alignment: .leading, spacing: 4) {
                  if let item = lookup[id] {
                    Text(item.series.isEmpty ? item.display : item.series).lineLimit(2)
                    Text(draft.subtitle(item)).font(.caption).foregroundStyle(.secondary)
                  } else {
                    Text(loading ? "正在加载…" : "影片不可用").foregroundStyle(.secondary)
                    if !loading {
                      Text(id).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                  }
                }.frame(maxWidth: .infinity, alignment: .leading)
              }.toggleStyle(MediaCheckboxStyle())
            }.onMove(perform: move)
            if !marked.isEmpty {
              Button("移除所选（\(marked.count)）", role: .destructive) {
                remove(marked)
              }.buttonStyle(MediaButtonStyle(.inline))
            }
          }
        }
      }
    }
  #endif
}
