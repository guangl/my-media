import MyMediaUI
import SwiftUI

struct OfflineHome: View {
  enum Panel: String, Identifiable {
    case downloads, cache
    var id: Self { self }

    @MainActor @ViewBuilder func destination(client: PlaybackClient) -> some View {
      switch self {
      case .downloads:
        if let store = DownloadStore.shared { DownloadsView(client: client, store: store) }
      case .cache:
        if let mirror = LibraryMirror.shared { CachedLibrary(client: client, mirror: mirror) }
      }
    }
  }

  let client: PlaybackClient
  let loading: Bool
  @Binding var panel: Panel?
  let retry: () -> Void
  @State private var works: [DownloadedWork] = []
  @State private var hasCache = false
  @State private var readFailed = false

  var body: some View {
    VStack(alignment: .leading, spacing: 20) {
      if works.isEmpty {
        MediaEmptyState(
          "暂时无法连接服务器", systemImage: "wifi.slash",
          description: Text(readFailed ? "无法读取本机下载。" : "恢复连接后会自动刷新首页。")
        ) {
          VStack(spacing: 8) {
            reconnect
            cacheButton
          }
        }.containerRelativeFrame(.vertical) { height, _ in height * 0.8 }
      } else {
        HStack {
          Label("服务器未连接", systemImage: "wifi.slash")
            .font(.subheadline).foregroundStyle(.secondary)
          Spacer()
          reconnect.buttonStyle(MediaButtonStyle(.inline))
        }
        HStack(alignment: .firstTextBaseline) {
          Text("离线可看").font(.title.bold())
          Spacer()
          Button("全部下载") { panel = .downloads }.buttonStyle(MediaButtonStyle(.inline))
        }
        ForEach(works.prefix(6)) { work in
          ShelfPlayButton(client: client, clip: work.clip, localQueue: work.episodes) {
            DownloadedCard(client: client, work: work)
          }.buttonStyle(MediaCardButtonStyle())
        }
        cacheButton
      }
    }
    .padding(.horizontal, Cinema.inset)
    .task(id: DownloadStore.shared?.revision) {
      do {
        works = try DownloadStore.shared?.offlineWorks(client.address) ?? []
        readFailed = DownloadStore.shared == nil
      } catch {
        works = []
        readFailed = true
      }
    }
    .task(id: panel) {
      let count = try? await LibraryMirror.shared?.status(client.address).count
      hasCache = (count ?? 0) > 0
    }
  }

  private var reconnect: some View {
    Button(loading ? "正在连接…" : "重新连接", systemImage: "arrow.clockwise", action: retry)
      .disabled(loading)
  }

  @ViewBuilder private var cacheButton: some View {
    if hasCache {
      Button("浏览本机资料", systemImage: "books.vertical") { panel = .cache }
        .buttonStyle(MediaButtonStyle(.inline))
    }
  }
}

private struct DownloadedCard: View {
  let client: PlaybackClient
  let work: DownloadedWork
  @State private var cover: CGImage?
  private var clip: Clip { work.clip }

  var body: some View {
    HStack(spacing: 16) {
      Color.secondary.opacity(0.12).frame(width: 76, height: 114)
        .overlay {
          if let cover {
            Image(decorative: cover, scale: 1).resizable().scaledToFill()
          } else {
            Image(systemName: "film").font(.title2).foregroundStyle(.secondary)
          }
        }.clipShape(.rect(cornerRadius: 10)).accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 6) {
        Text(clip.workLabel).font(.headline).lineLimit(2)
        if !clip.episode.isEmpty {
          let season = clip.season.isEmpty ? "" : "第 " + clip.season + " 季 · "
          Text(season + "第 " + clip.episode + " 集").font(.subheadline).foregroundStyle(.secondary)
        }
        Text(
          clip.shelfTime.isEmpty ? (clip.progress.watched ? "已看" : "未看") : "看到 " + clip.shelfTime
        )
        .font(.footnote).foregroundStyle(.secondary)
        if !clip.shelfTime.isEmpty, clip.progress.duration > 0 {
          MediaProgress(clip.progress.position / clip.progress.duration)
        }
      }.frame(maxWidth: .infinity, alignment: .leading)
      Image(systemName: "play.circle.fill").font(.largeTitle).foregroundStyle(.tint)
    }
    .contentShape(Rectangle())
    .accessibilityElement(children: .combine)
    .accessibilityLabel(clip.workLabel + "，" + clip.shelfPlayTitle)
    .task(id: work.id) {
      let server = client.address
      let row = try? DownloadStore.shared?.lookup(server, item: work.id)
      var bytes = row?.poster
      if bytes == nil, !clip.thumbnail.isEmpty {
        bytes = try? await LibraryMirror.shared?.image(server, path: clip.thumbnail)
      }
      guard !Task.isCancelled, let bytes else { return }
      cover = await LivePoster(clip: clip, server: "", local: bytes)?.cover()
    }
  }
}
