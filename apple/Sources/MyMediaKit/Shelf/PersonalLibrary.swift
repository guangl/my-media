import SwiftData
import SwiftUI

struct PersonalLibrary: View {
  let client: PlaybackClient
  private var store: ShelfStore { ShelfStore.shared(client) }
  @State private var panel: Panel?
  @State private var connection = "正在连接"
  @State private var downloaded: Int?
  @Environment(\.colorScheme) private var scheme

  enum Panel: String, Identifiable, CaseIterable {
    case favorites, downloads, playlists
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
            tile(.favorites, "我的收藏", "heart", .pink, String(store.data.visibleFavorites.count))
            tile(
              .downloads, "下载", "arrow.down.circle", Cinema.tint(scheme),
              downloaded.map { String($0) } ?? "—")
          }
          Button {
            panel = .playlists
          } label: {
            row("播放列表", "music.note.list", String(store.data.playlists.count))
          }.buttonStyle(.plain)
          Text("设备与连接").font(.title2.bold()).padding(.top, 12)
          NavigationLink {
            ConnectionView().navigationTitle("家庭媒体库")
          } label: {
            row("家庭媒体库", "server.rack", connection)
          }.buttonStyle(.plain)
        }.padding(Cinema.inset)
      }
      .background { Wallpaper() }
      #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
      #endif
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

  @ViewBuilder func destination(_ panel: Panel) -> some View {
    switch panel {
    case .favorites: FavoriteLibrary(store: store).presentationDragIndicator(.visible)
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

  private func refresh() async {
    let endpoint = client.address
    async let status = try? StatusClient.fetch(endpoint)
    await store.sync()
    let connected = await status?.initialized == true
    guard !Task.isCancelled else { return }
    connection = connected ? "已连接" : "未连接"
  }
}
