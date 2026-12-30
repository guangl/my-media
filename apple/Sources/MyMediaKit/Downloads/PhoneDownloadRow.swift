#if os(iOS)
  import MyMediaUI
  import SwiftUI

  struct PhoneDownloadRow: View {
    let client: PlaybackClient
    let store: DownloadStore
    let row: OfflineCopy
    let playable: Bool
    let queue: (Clip) -> [Clip]
    let batch: () -> Void
    let remove: () -> Void
    @State private var cover: CGImage?

    var body: some View {
      HStack(spacing: 4) {
        if playable, let clip = row.playbackClip {
          PlaybackLink {
            PlayerScreen(
              client: client, clip: clip, episodes: queue(clip), mode: "auto", exactVersion: true)
          } label: {
            information(clip)
          }.buttonStyle(.plain).accessibilityLabel("播放 " + row.title)
            .accessibilityValue(watchState)
        } else {
          information(row.clip)
          transferButton
        }
        Menu {
          if playable, let clip = row.clip {
            OfflineMarkButton(client: client, clip: clip, copy: row, batchAction: batch)
            Divider()
          } else if row.queued && !store.running(row) {
            Button("优先下载", systemImage: "arrow.up.to.line") { store.prioritize(row) }
          }
          removeButton
        } label: {
          Image(systemName: "ellipsis").font(.headline).foregroundStyle(.secondary)
            .frame(width: 44, height: 44).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel("更多操作，" + row.title)
      }
      .swipeActions(allowsFullSwipe: false) { removeButton }
    }

    private var removeButton: some View {
      Button(playable ? "移除本地副本" : "取消下载", systemImage: "trash", role: .destructive, action: remove)
    }

    @ViewBuilder private var transferButton: some View {
      if let clip = row.clip {
        let retry = !row.problem.isEmpty || row.ready
        Button {
          if row.queued { store.pause(row) } else { store.enqueue([clip], server: client.address) }
        } label: {
          Image(systemName: row.queued ? "pause.fill" : retry ? "arrow.clockwise" : "arrow.down")
            .font(.subheadline.bold()).foregroundStyle(.tint)
            .frame(width: 34, height: 34).background(.tint.opacity(0.14), in: Circle())
            .frame(width: 44, height: 44).contentShape(Rectangle())
        }.buttonStyle(.plain)
          .accessibilityLabel((row.queued ? "暂停" : retry ? "重新下载" : "继续下载") + row.title)
      }
    }

    private var watchState: String {
      row.watched ? "已看" : row.position > 0 ? "看到 " + clockText(row.position) : "未看"
    }

    private func information(_ clip: Clip?) -> some View {
      HStack(spacing: 14) {
        poster
        VStack(alignment: .leading, spacing: 6) {
          Text(clip.flatMap { $0.workLabel.isEmpty ? nil : $0.workLabel } ?? row.title).font(
            .headline
          ).lineLimit(2)
          if let clip, !clip.episode.isEmpty {
            Text(
              clip.season.isEmpty
                ? "第 \(clip.episode) 集" : "第 \(clip.season) 季 · 第 \(clip.episode) 集"
            )
            .font(.subheadline).foregroundStyle(.secondary)
          }
          if playable {
            Text(bytes(row.received) + " · " + watchState).font(.footnote).foregroundStyle(
              .secondary)
          } else {
            progress
          }
        }.frame(maxWidth: .infinity, alignment: .leading)
      }.contentShape(Rectangle())
    }

    private var poster: some View {
      Color.secondary.opacity(0.1).frame(width: 66, height: 99)
        .overlay {
          if let cover {
            Image(decorative: cover, scale: 1).resizable().scaledToFill()
          } else {
            Image(systemName: "film").foregroundStyle(.secondary)
          }
        }
        .clipShape(.rect(cornerRadius: 9))
        .overlay {
          if playable {
            Image(systemName: "play.fill").font(.callout).foregroundStyle(.white)
              .frame(width: 34, height: 34).background(.black.opacity(0.55), in: Circle())
          }
        }
        .accessibilityHidden(true)
        .task(id: row.key) {
          cover = await LivePoster(clip: row.clip, server: client.address, local: row.poster)?
            .cover()
        }
    }

    private func bytes(_ count: Int64) -> String {
      ByteCountFormatter.string(fromByteCount: count, countStyle: .file)
    }

    @ViewBuilder private var progress: some View {
      let phase = store.phase(row)
      let count = store.displayedBytes(row)
      if phase == .downloading && row.size > 0 {
        let fraction = Double(count) / Double(row.size)
        MediaProgress(fraction, label: "下载进度")
        HStack {
          Text(
            count > 0 && fraction < 0.01
              ? "<1%"
              : fraction.formatted(.percent.rounded(rule: .down).precision(.fractionLength(0))))
          Spacer(minLength: 4)
          TimelineView(.periodic(from: .now, by: 1)) { _ in
            let rate = store.speed(row)
            if count == row.size {
              Text("正在校验")
            } else if rate.isFinite && rate >= 1 && rate < Double(Int64.max) {
              Text(bytes(Int64(rate)) + "/s")
            } else {
              Text(count > 0 ? "正在下载" : "正在连接")
            }
          }
        }.monospacedDigit().font(.footnote).foregroundStyle(.secondary)
        Text(bytes(count) + " / " + bytes(row.size)).font(.caption).foregroundStyle(.secondary)
      } else if !row.problem.isEmpty {
        Text(row.problem).font(.footnote).foregroundStyle(.orange).fixedSize(
          horizontal: false, vertical: true)
      } else {
        HStack(spacing: 6) {
          if phase == .preparing || phase == .companions {
            ProgressView().controlSize(.small)
          }
          Text(row.ready && !row.queued ? "本机文件不可用" : phase.rawValue)
          if phase == .paused && row.received > 0 && !row.ready { Text(bytes(row.received)) }
        }.font(.footnote).foregroundStyle(phase == .paused ? Color.secondary : Color.accentColor)
      }
    }
  }
#endif
