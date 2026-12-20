import SwiftUI

struct PlaylistRow: View {
  let store: ShelfStore
  let list: Playlist
  var featured = false
  @State private var cover: Clip?

  var body: some View {
    Group {
      if featured { card } else { row }
    }
    .contentShape(Rectangle())
    .task(id: list.coverID.isEmpty ? list.items.first : list.coverID) {
      let id = list.coverID.isEmpty ? list.items.first : list.coverID
      cover = nil
      if let id {
        let item = await store.available([id]).first
        if !Task.isCancelled { cover = item }
      }
    }
  }

  private var card: some View {
    ZStack(alignment: .bottomLeading) {
      Rectangle().fill(Color.indigo.gradient)
      if let cover {
        CinemaImage(client: store.client, item: cover, width: 480)
      } else {
        Image(systemName: "play.rectangle.on.rectangle")
          .font(.system(size: 68)).foregroundStyle(.white.opacity(0.22))
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing).padding(
            .trailing, 16)
      }
      LinearGradient(
        colors: [.black.opacity(0.08), .black.opacity(0.82)], startPoint: .top, endPoint: .bottom)
      VStack(alignment: .leading, spacing: 6) {
        Text(list.title).font(.title2.bold()).lineLimit(2)
        Label("\(list.items.count) 项", systemImage: "play.rectangle.on.rectangle")
          .font(.body).foregroundStyle(.white.opacity(0.9))
      }.foregroundStyle(.white).padding(18)
    }
    .frame(height: 144)
    .clipShape(.rect(cornerRadius: 16))
    .accessibilityElement(children: .combine)
  }

  private var row: some View {
    HStack(spacing: 14) {
      RoundedRectangle(cornerRadius: 10).fill(.secondary.opacity(0.12))
        .frame(width: 52, height: 70)
        .overlay {
          if let cover {
            Thumbnail(client: store.client, clip: cover, width: 480, fill: true)
          } else {
            Image(systemName: "play.rectangle.on.rectangle").foregroundStyle(.secondary)
          }
        }.clipShape(.rect(cornerRadius: 10))
      VStack(alignment: .leading, spacing: 5) {
        Text(list.title).font(.headline).lineLimit(2)
        Text("\(list.items.count) 项").font(.subheadline).foregroundStyle(.secondary)
      }
      Spacer()
      if list.pinned { Image(systemName: "pin.fill").foregroundStyle(.secondary) }
    }

  }
}

struct PlaylistLibrary: View {
  let store: ShelfStore
  var initialID: String?
  #if os(macOS)
    var body: some View { PlaylistWorkspace(store: store, initialID: initialID) }
  #else
    @State private var creating = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
      NavigationStack {
        VStack(spacing: 0) {
          List {
            if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
            ForEach(store.data.playlists, id: \.id) { list in

              NavigationLink {
                PlaylistView(store: store, id: list.id)
              } label: {
                PlaylistRow(store: store, list: list)
              }

            }
          }
          .listStyle(.plain)
          .overlay {
            if store.data.playlists.isEmpty && store.message.isEmpty {
              ContentUnavailableView {
                Label("暂无播放列表", systemImage: "play.rectangle.on.rectangle")
              } actions: {
                #if os(iOS)
                  Button("新建播放列表") { creating = true }.buttonStyle(.borderedProminent)
                #endif
              }
            }
          }
        }
        #if os(iOS)
          .navigationTitle("播放列表")
          .toolbar {
            ToolbarItem(placement: .cancellationAction) {
              Button("关闭", systemImage: "xmark") { dismiss() }
            }
            ToolbarItem(placement: .primaryAction) {
              Button("新建播放列表", systemImage: "plus") { creating = true }
            }
          }
        #endif
        .sheet(isPresented: $creating) { PlaylistEditor(store: store, list: .new()) }
        .task { await store.sync() }
      }
      .frame(minWidth: 300, minHeight: 380)
    }
  #endif
}

#if os(macOS)
  private struct PlaylistWorkspace: View {
    let store: ShelfStore
    var initialID: String?
    @Environment(\.dismiss) private var dismiss
    @State private var selection: String?
    @State private var compact = false
    @State private var creation: Playlist?
    @State private var pending: Playlist?
    @State private var dirty = false
    @State private var confirming = false
    @State private var generation = 0
    @State private var fetched = false

    private var current: Playlist? {
      creation ?? store.data.playlists.first { $0.id == selection } ?? store.data.playlists.first
    }

    var body: some View {
      NavigationStack {
        if let list = current {
          let layout =
            compact ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 0))
          layout {
            if compact {
              HStack {
                Menu(list.title.isEmpty ? "播放列表" : list.title) {
                  ForEach(store.data.playlists, id: \.id) { row in
                    Button(row.title) { select(row) }
                  }
                }.lineLimit(1)
                Spacer()
                Button("新建播放列表", systemImage: "plus.circle") { select(.new()) }
              }.padding(12)
            } else {
              VStack(alignment: .leading, spacing: 12) {
                HStack {
                  Text("播放列表").font(.title2.bold())
                  Spacer()
                }.padding(.horizontal, 18).padding(.top, 20)
                ScrollView {
                  LazyVStack(spacing: 4) {
                    ForEach(store.data.playlists, id: \.id) { list in
                      let active = current?.id == list.id
                      Button {
                        select(list)
                      } label: {
                        PlaylistRow(store: store, list: list)
                          .padding(10).background(
                            .primary.opacity(active ? 0.09 : 0), in: .rect(cornerRadius: 12))
                      }.buttonStyle(.plain).accessibilityAddTraits(active ? .isSelected : [])
                    }
                  }.padding(.horizontal, 8)
                }
                Button("新建播放列表", systemImage: "plus.circle") { select(.new()) }
                  .buttonStyle(.plain).padding(18).keyboardShortcut(
                    "n", modifiers: [.command, .shift])
              }.frame(width: 206).background(.primary.opacity(0.035))
            }
            Divider()
            PlaylistEditor(
              store: store, list: list, changed: $dirty,
              finish: { saved in
                dirty = false
                creation = nil
                if saved != nil { dismiss() }
                generation += 1
              }
            ).id("\(list.id)-\(generation)")
          }
        } else {
          VStack(spacing: 0) {
            HStack {
              Text("播放列表").font(.title2.bold())
              Spacer()
              Button("关闭", systemImage: "xmark") { dismiss() }
                .buttonStyle(.plain).labelStyle(.iconOnly).keyboardShortcut(.cancelAction).help(
                  "关闭")
            }.padding(20)
            Divider()
            Spacer()
            if store.busy || !fetched {
              ProgressView("正在加载播放列表")
            } else {
              Image(systemName: "play.rectangle.on.rectangle").font(.system(size: 34))
                .foregroundStyle(.secondary)
              Text(store.message.isEmpty ? "暂无播放列表" : store.message).font(.headline).padding(
                .vertical, 12)
              Button("新建播放列表", systemImage: "plus") { select(.new()) }.buttonStyle(
                .borderedProminent)
            }
            Spacer()
          }
        }
      }
      .mediaPanelSize(
        current == nil ? 420 : 760, current == nil ? 270 : 500, minimum: current == nil ? 360 : 500
      )
      .onGeometryChange(for: Bool.self) {
        $0.size.width < 710
      } action: {
        compact = $0
      }
      .mediaPanelTheme()
      .interactiveDismissDisabled(dirty)
      .onAppear { if selection == nil { selection = initialID } }
      .task {
        await store.sync()
        fetched = true
      }
      .confirmationDialog("放弃未完成的修改？", isPresented: $confirming, titleVisibility: .visible) {
        Button("放弃修改", role: .destructive) { if let pending { switchTo(pending) } }
        Button("继续编辑", role: .cancel) {}
      }
    }

    private func select(_ list: Playlist) {
      guard list.id != current?.id else { return }
      if dirty {
        pending = list
        confirming = true
      } else {
        switchTo(list)
      }
    }

    private func switchTo(_ list: Playlist) {
      dirty = false
      creation = list.title.isEmpty ? list : nil
      selection = list.id
      pending = nil
    }
  }
#endif
