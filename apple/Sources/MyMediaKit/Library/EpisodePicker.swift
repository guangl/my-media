import MyMediaUI
import SwiftUI

struct EpisodePicker<Controls: View>: View {
  let client: PlaybackClient
  let episodes: [Clip]
  let current: Clip
  @Binding var selected: Clip?
  let resume: Clip?
  var loadPage: ([String]) async -> Void = { _ in }
  @ViewBuilder let controls: () -> Controls
  @State private var centered: String?
  #if os(macOS)
    @FocusState private var focus: String?
    @State private var width: CGFloat = 200
  #else
    @State private var width: CGFloat = 154
  #endif

  var body: some View {
    let groups = EpisodeSection.group(episodes)
    if let season = groups.first(where: { $0.id == current.season }) ?? groups.first {
      let rows = season.representatives(currentID: current.id)
      VStack(alignment: .leading, spacing: 14) {
        HStack {
          if groups.count > 1 {
            Menu(season.title) {
              ForEach(groups) { group in
                Button(group.title) {
                  selected = group.id == resume?.season ? resume : group.items.first
                }
              }
            }.fixedSize()
          } else {
            Text(season.title).font(.headline)
          }
          #if os(macOS)
            Text(EpisodeSection.progressLabel(for: rows)).font(.subheadline).foregroundStyle(
              .secondary)
          #else
            Text("共 \(rows.count) 集").font(.subheadline).foregroundStyle(.secondary)
          #endif
          Spacer()
          #if os(macOS)
            controls()
          #endif
        }
        ScrollView(.horizontal, showsIndicators: false) {
          LazyHStack(alignment: .top, spacing: 12) {
            ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
              episodeButton(row)
                #if os(macOS)
                  .focused($focus, equals: row.id)
                  .onKeyPress(.leftArrow) {
                    move(-1, rows: rows, from: row.id)
                    return .handled
                  }
                  .onKeyPress(.rightArrow) {
                    move(1, rows: rows, from: row.id)
                    return .handled
                  }
                #endif
                .id(row.id)
                .task(id: row.id) {
                  let start = index / 12 * 12
                  if index == start || row.id == current.id {
                    await loadPage(Array(rows.dropFirst(start).prefix(12).map(\.id)))
                  }
                }
                #if os(macOS)
                  .onHover { inside in
                    if inside && index % 12 == 10 {
                      let ids = rows.dropFirst(index + 2).prefix(12).map(\.id)
                      Task { await loadPage(ids) }
                    }
                  }
                #endif
            }
          }.scrollTargetLayout().padding(4)
        }
        .task(id: current.id, priority: .utility) {
          await prefetchArtwork(
            EpisodeSection.nearbyStills(rows, current: current, client: client), pixels: 640)
        }
        .onGeometryChange(for: CGFloat.self) {
          $0.size.width
        } action: { space in
          #if os(macOS)
            width = max(140, (space - 56) / 5)
          #else
            width = min(240, max(120, (space - 32) / 2))
          #endif
        }
        .scrollPosition(id: $centered, anchor: .center)
        .onChange(of: current.id, initial: true) { centered = current.id }
        if let resume, resume.id != current.id {
          Button("回到续播集", systemImage: "arrow.uturn.backward") { selected = resume }
        }
      }
    }
  }

  #if os(macOS)
    private func move(_ offset: Int, rows: [Clip], from: String) {
      guard
        let target = EpisodeSection.target(
          in: rows, from: from, offset: offset)
      else { return }
      centered = target
      focus = target
    }
  #endif

  private func episodeButton(_ row: Clip) -> some View {
    let active = current.id == row.id
    #if os(macOS)
      let title = row.detail("episodeTitle")
      let number = row.episode.isEmpty ? row.title : "第 " + row.episode + " 集"
    #endif
    return Button {
      selected = row
    } label: {
      VStack(alignment: .leading, spacing: 8) {
        still(row, width: width)
          .overlay {
            if active { RoundedRectangle(cornerRadius: 10).stroke(.tint, lineWidth: 3) }
          }
        #if os(iOS)
          Text(row.episodeCaption).font(.subheadline.weight(.medium))
            .multilineTextAlignment(.leading).lineLimit(2, reservesSpace: true)
        #else
          Text(title.isEmpty ? number : title).bold().lineLimit(1)
            .foregroundStyle(active ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
          Text(title.isEmpty ? row.episodeDuration : number)
            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
        #endif
      }.frame(width: width, alignment: .leading)
    }.buttonStyle(.plain)
      .accessibilityAddTraits(active ? .isSelected : [])
      .accessibilityValue(ClipProgress(item: row).label)
      .accessibilityHint(row.episodeBlock ?? "选择后可在顶部播放")
  }

  private func episodeFallback(_ row: Clip) -> some View {
    ZStack {
      LinearGradient(
        colors: [Color.secondary.opacity(0.14), Color.secondary.opacity(0.05)],
        startPoint: .topLeading, endPoint: .bottomTrailing)
      if row.episode.isEmpty {
        Image(systemName: "film").font(.title)
      } else {
        Text("第 \(row.episode) 集").font(.headline.monospacedDigit())
      }
    }.foregroundStyle(.secondary).accessibilityHidden(true)
  }

  private func still(_ row: Clip, width: CGFloat) -> some View {
    Group {
      if let url = row.detailImage(row.detail("still"), client: client) {
        MediaArtwork(url: url, pixels: 640) { phase in
          if let image = phase.image {
            image.resizable().scaledToFill()
          } else {
            episodeFallback(row)
          }
        }
      } else {
        episodeFallback(row)
      }
    }.frame(width: width, height: width * 9 / 16)
      .overlay(alignment: .bottom) {
        if !row.progress.watched, let progress = ClipProgress(item: row).fraction {
          ProgressView(value: progress).progressViewStyle(.linear)
        }
      }
      .overlay(alignment: .topTrailing) {
        EpisodeStatus(row: row, client: client).id([client.address, row.id])
      }.clipShape(.rect(cornerRadius: 10))
  }
}

private struct EpisodeStatus: View {
  let row: Clip
  let client: PlaybackClient
  @State private var local = false

  var body: some View {
    ZStack(alignment: .topTrailing) {
      Color.clear.frame(width: 1, height: 1)
      if !row.playable || local {
        Text(row.playable ? "已下载" : "不可播放")
          .font(.caption.bold()).foregroundStyle(.white)
          .padding(5).background(.black.opacity(0.7), in: .rect(cornerRadius: 5)).padding(5)
      } else if !row.progress.watched && row.progress.position <= 0 {
        Path { path in
          path.move(to: .zero)
          path.addLine(to: CGPoint(x: 22, y: 0))
          path.addLine(to: CGPoint(x: 22, y: 22))
          path.closeSubpath()
        }.fill(.orange).frame(width: 22, height: 22)
      }

    }.task(id: DownloadStore.shared?.revision) {
      guard row.playable, !Task.isCancelled else { return }
      local = row.downloaded(on: client)
    }
  }
}
