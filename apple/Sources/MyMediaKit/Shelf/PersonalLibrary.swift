#if os(iOS)
  import SwiftData
  import SwiftUI

  struct PersonalLibrary: View {
    let client: PlaybackClient
    private var store: ShelfStore { ShelfStore.shared(client) }
    @State private var panel: Panel?
    @State private var history: WatchReply?
    @State private var recent: [Clip] = []
    @State private var bookmarks = "—"
    @State private var connection = "正在连接"
    @State private var downloaded: Int?
    @Environment(\.colorScheme) private var scheme

    private enum Panel: String, Identifiable {
      case favorites, downloads, history, bookmarks, playlists
      var id: String { rawValue }
    }

    private var card: Color {
      scheme == .dark ? Color(red: 0.118, green: 0.141, blue: 0.176) : .white
    }

    var body: some View {
      NavigationStack {
        ScrollView {
          VStack(alignment: .leading, spacing: 12) {
            HStack {
              Text("我的").font(.largeTitle.bold())
              Spacer()
              NavigationLink {
                ViewingSettings(client: client)
              } label: {
                Label("设置", systemImage: "gearshape").font(.headline).frame(minHeight: 44)
              }
            }.padding(.bottom, 6)
            LazyVGrid(
              columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible())], spacing: 12
            ) {
              tile(.favorites, "我的收藏", "heart", .pink, String(store.data.favorites.count))
              tile(
                .downloads, "下载", "arrow.down.circle", Cinema.tint(scheme),
                downloaded.map { String($0) } ?? "—")
              tile(
                .history, "观看历史", "clock.arrow.circlepath", .blue,
                history.map { String($0.count) } ?? "—")
              tile(.bookmarks, "我的书签", "bookmark", .orange, bookmarks)
            }
            Button {
              panel = .playlists
            } label: {
              row("播放列表", "music.note.list", "\(store.data.playlists.count) 个片单")
            }.buttonStyle(.plain)
            Text("最近观看").font(.title2.bold()).padding(.top, 12)
            if recent.isEmpty {
              Text(history == nil ? (connection == "未连接" ? "暂时无法读取观看历史" : "正在读取观看历史") : "暂无观看记录")
                .foregroundStyle(.secondary)
            }
            ForEach(recent, id: \.id) { item in
              NavigationLink {
                HistoryPlayback(client: client, record: item.progress, clip: item)
              } label: {
                recentRow(item)
              }.buttonStyle(.plain)
              Divider()
            }
            Text("设备与连接").font(.title2.bold()).padding(.top, 12)
            NavigationLink {
              ConnectionView().navigationTitle("家庭媒体库")
            } label: {
              row("家庭媒体库", "server.rack", connection)
            }.buttonStyle(.plain)
          }.padding(Cinema.inset)
        }
        .background { Wallpaper() }
        .toolbar(.hidden, for: .navigationBar)
        .sheet(item: $panel) { destination($0) }
        .task(id: panel) { if panel == nil { await refresh() } }
        .refreshable { await refresh() }
        .task(id: DownloadStore.shared?.revision) {
          if let downloads = DownloadStore.shared {
            let server = client.address
            let request = FetchDescriptor<OfflineCopy>(
              predicate: #Predicate { $0.server == server })
            downloaded = try? downloads.context.fetchCount(request)
          }
        }
      }
    }

    @ViewBuilder private func destination(_ panel: Panel) -> some View {
      switch panel {
      case .favorites: FavoriteLibrary(store: store).presentationDragIndicator(.visible)
      case .history: HistoryView(client: client)
      case .bookmarks: BookmarkLibrary(client: client)
      case .playlists: PlaylistLibrary(store: store)
      case .downloads:
        if let downloads = DownloadStore.shared {
          DownloadsView(client: client, store: downloads)
        } else {
          ContentUnavailableView("无法打开下载目录", systemImage: "externaldrive.badge.xmark")
        }
      }
    }

    private func tile(
      _ target: Panel, _ title: String, _ icon: String, _ color: Color, _ value: String
    ) -> some View {
      Button {
        panel = target
      } label: {
        VStack(alignment: .leading, spacing: 15) {
          HStack {
            Image(systemName: icon).font(.title2).foregroundStyle(color)
            Spacer()
            Text(value).monospacedDigit().foregroundStyle(.secondary)
          }
          Text(title).font(.headline)
        }.padding(16).background(card, in: .rect(cornerRadius: 18))
      }.buttonStyle(.plain)
    }

    private func row(_ title: String, _ icon: String, _ value: String) -> some View {
      HStack(spacing: 12) {
        Image(systemName: icon).foregroundStyle(Cinema.tint(scheme))
        Text(title).font(.headline)
        Spacer()
        Text(value).foregroundStyle(.secondary)
        Image(systemName: "chevron.right").font(.caption).foregroundStyle(.secondary)
      }.padding(16).background(card, in: .rect(cornerRadius: 18))
    }

    private func recentRow(_ item: Clip) -> some View {
      HStack(spacing: 12) {
        Thumbnail(client: client, clip: item, width: 240, fill: true)
          .frame(width: 112, height: 63).clipped()
          .overlay(alignment: .bottom) {
            if let fraction = ClipProgress(item: item).fraction { ProgressView(value: fraction) }
          }.clipShape(.rect(cornerRadius: 10))
        VStack(alignment: .leading, spacing: 5) {
          Text(item.series.isEmpty ? item.title : item.series).font(.headline).lineLimit(1)
          Text(detail(item)).font(.caption).foregroundStyle(.secondary)
        }
        Spacer(minLength: 0)
        Image(systemName: "play.circle").font(.title3)
      }.contentShape(Rectangle())
    }

    private func detail(_ item: Clip) -> String {
      var parts = [
        item.episode.isEmpty ? item.libraryName : "第 \(item.episode) 集",
        "进度 " + historyTime(item.progress.position),
      ]
      if item.downloaded(on: client) {
        parts.append("已下载")
      }
      return parts.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func refresh() async {
      let client = self.client
      async let records = try? client.records("history")
      async let marks = try? client.records("bookmarks")
      await store.sync()
      if let page = await records, !Task.isCancelled {
        connection = "已连接"
        history = page
        let rows = recentRecords(page.records)
        let items = await store.available(rows.map(\.itemID))
        guard !Task.isCancelled else { return }
        recent = rows.compactMap { row in
          guard var item = items.first(where: { $0.id == row.itemID }) else { return nil }
          item.progress = row
          return item
        }
      } else if !Task.isCancelled {
        connection = "未连接"
      }
      if let result = await marks, !Task.isCancelled {
        bookmarks = String(result.bookmarks.count) + (result.next.isEmpty ? "" : "+")
      }
    }
  }
#endif
