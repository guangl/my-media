import MyMediaUI
import SwiftUI

struct EpisodePicker<Controls: View>: View {
  let client: PlaybackClient
  let episodes: [Clip]
  let current: Clip
  let resume: Clip?
  let window: EpisodeWindow
  let request: (String) -> Void
  @ViewBuilder let controls: () -> Controls
  @State private var centered: String?
  @State private var finding = false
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
      let totals = window.seasons.first { $0.season == season.id }
      VStack(alignment: .leading, spacing: 14) {
        HStack {
          if window.seasons.count > 1 {
            Menu(season.title) {
              ForEach(window.seasons, id: \.season) { group in
                Button(EpisodeSection(id: group.season, items: []).title) {
                  guard group.season != season.id else { return }
                  request(
                    resume?.season == group.season ? resume?.id ?? group.firstID : group.firstID)
                }
              }
            }.fixedSize()
          } else if groups.count > 1 {
            Menu(season.title) {
              ForEach(groups) { group in
                Button(group.title) {
                  guard group.id != season.id else { return }
                  if let target = group.id == resume?.season ? resume : group.items.first {
                    request(target.id)
                  }
                }
              }
            }.fixedSize()
          } else {
            Text(season.title).font(.headline)
          }
          #if os(macOS)
            Text(
              totals.map {
                "共 \($0.count) 集 · 已看 \($0.watched) · 未看 \($0.count - $0.watched)"
              } ?? EpisodeSection.progressLabel(for: rows)
            ).font(.subheadline).foregroundStyle(
              .secondary)
          #else
            Text("共 \(totals.map { Int($0.count) } ?? rows.count) 集").font(.subheadline)
              .foregroundStyle(.secondary)
          #endif
          Spacer()
          #if os(macOS)
            controls()
          #endif
          Button("查找分集", systemImage: "list.bullet.rectangle") {
            finding = true
          }
          .buttonStyle(MediaButtonStyle(.inline))
          .fixedSize()
          .mediaSheet(isPresented: $finding) {
            EpisodeFinder(
              catalog: CatalogClient(client.address), episodes: episodes, current: current,
              totals: window.seasons, select: request)
          }
        }
        ScrollViewReader { proxy in
          ScrollView(.horizontal, showsIndicators: false) {
            LazyHStack(alignment: .top, spacing: 12) {
              ForEach(rows, id: \.id) { row in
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
              }
            }.scrollTargetLayout().padding(4)
          }
          .task(
            id: [centered ?? current.id, rows.first?.id ?? "", rows.last?.id ?? ""],
            priority: .utility
          ) {
            // Skip transient cells during a fast fling. Visible cells load their own artwork.
            try? await Task.sleep(for: .milliseconds(65))
            guard !Task.isCancelled,
              let index = rows.firstIndex(where: { $0.id == (centered ?? current.id) })
            else { return }
            let urls = [-2, 2, -3, 3, -4, 4].compactMap { delta -> URL? in
              guard rows.indices.contains(index + delta) else { return nil }
              let row = rows[index + delta]
              return row.detailImage(row.detail("still"), client: client)
            }
            await prefetchArtwork(urls, pixels: 640)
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
          .defaultScrollAnchor(
            rows.last?.id == current.id ? .trailing : .leading, for: .initialOffset
          )
          .scrollPosition(id: $centered, anchor: .center)
          .onChange(of: centered) { _, id in
            guard let id else { return }
            let anchor = window.prefetch(id, in: episodes)
            if !anchor.isEmpty { request(anchor) }
          }
          .onChange(of: current.id, initial: true) { centered = current.id }
          .onChange(of: rows.first?.id) { previous, _ in
            guard let previous, rows.contains(where: { $0.id == previous }),
              let centered, rows.contains(where: { $0.id == centered })
            else { return }
            proxy.scrollTo(centered, anchor: .center)
          }
          .onChange(of: width, initial: true) {
            proxy.scrollTo(current.id, anchor: rows.last?.id == current.id ? .trailing : .center)
          }
        }
        .id(season.id)
        if let resume, resume.id != current.id {
          Button("回到续播集", systemImage: "arrow.uturn.backward") {
            request(resume.id)
          }.buttonStyle(MediaButtonStyle(.capsule))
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
      request(row.id)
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
          DesktopEpisodeCaption(title: title.isEmpty ? number : title)
            .foregroundStyle(active ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
          Text(title.isEmpty ? row.episodeDuration : number)
            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
        #endif
      }.frame(width: width, alignment: .leading)
    }.buttonStyle(MediaCardButtonStyle())
      #if os(macOS)
        .help(row.episodeCaption)
      #endif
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
          MediaProgress(progress, overlay: true)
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
        MediaBadge(row.playable ? "已下载" : "不可播放")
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

#if os(macOS)
  struct DesktopEpisodeCaption: View {
    let title: String

    var body: some View {
      Text(title).bold()
        .multilineTextAlignment(.leading).lineLimit(2, reservesSpace: true)
        .fixedSize(horizontal: false, vertical: true)
    }
  }
#endif
