import MyMediaUI
import SwiftUI

struct HomeCards: View {
  @Environment(\.cinemaStyle) private var style
  let row: HomeRow
  let store: ShelfStore
  let items: [Clip]
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
  #else
    private var compact: Bool { false }
  #endif
  var library: String?
  var summaries: [String: WorkSummary] = [:]
  var groups: [MovieSet] = []
  var leadingBanner = false
  var onDismiss: ((Clip) -> Void)?
  #if os(macOS)
    private let landscape: CGFloat = 254
    private let portrait: CGFloat = 162
  #else
    private let landscape: CGFloat = 194
    private let portrait: CGFloat = 110
  #endif
  var body: some View {
    if row.id == .featured {
      FeatureBanner(
        store: store, items: items, leadingBanner: leadingBanner)
    } else if row.grid {
      LazyVGrid(
        columns: PosterLayout().columns(
          grid: true, spacing: CGFloat(style.spacing), themeWidth: style.posterWidth,
          compact: compact && row.id != .continuing),
        spacing: CGFloat(style.spacing)
      ) { cards }.scrollTargetLayout()
    } else {
      ScrollView(.horizontal) {
        LazyHStack(alignment: .top, spacing: CGFloat(style.spacing)) { cards }
      }
      .scrollIndicators(.hidden)
    }
  }
  private var posterWidth: CGFloat { style.posterWidth.map { CGFloat($0) } ?? portrait }
  @ViewBuilder private var cards: some View {
    ForEach(groups) { group in
      NavigationLink {
        MovieSetView(client: store.client, group: group)
      } label: {
        MovieSetCard(group: group, client: store.client, grid: true).frame(
          width: row.grid ? nil : posterWidth)
      }.buttonStyle(.plain)
    }
    ForEach(items, id: \.id) { clip in
      let resume = row.id == .continuing
      let summary = ViewingChanges.shared.summary(store.client.address, clip, summaries[clip.id])
      let tile = HomeTile(
        item: clip, client: store.client, resume: resume,
        arrival: library == nil && row.id == .recent,
        libraryWork: library != nil,
        summary: summary,
        status: library == nil
          ? nil : ViewingChanges.shared.status(store.client.address, clip, summary),
        saved: (library != nil && clip.favorite)
          || store.data.favorites.contains { $0.kind == "work" && $0.itemID == clip.id }
      )
      .frame(
        width: row.grid ? nil : (resume ? landscape : posterWidth),
        alignment: .leading)
      Group {
        if library != nil && ["music", "novel", "comic"].contains(clip.libraryKind) {
          NavigationLink {
            LocalIndex(
              client: store.client, library: clip.libraryID, item: clip, kind: clip.libraryKind)
          } label: {
            tile
          }
        } else if row.startsPlayback(clip) {
          PlaybackLink {
            DirectPlayback(client: store.client, clip: clip)
          } label: {
            tile
          }
        } else {
          NavigationLink {
            ClipDetail(
              client: store.client, library: clip.libraryID, clip: clip,
              exactEpisode: library == nil && row.exactEpisode)
          } label: {
            tile
          }
        }
      }.buttonStyle(.plain).id(clip.id)
        .contextMenu {
          if resume {
            Button("移出继续观看，保留历史") {
              if let onDismiss {
                onDismiss(clip)
              } else {
                Task { await store.change("dismiss", item: clip.id) }
              }
            }
          }
        }
    }
  }
}

struct HomeTile: View {
  @Environment(\.cinemaStyle) private var style
  let item: Clip
  let client: PlaybackClient
  let resume: Bool
  var arrival = false
  var libraryWork = false
  var summary: WorkSummary?
  var status: LibraryViewingStatus?
  var saved = false
  var caption: String {
    if resume {
      let remaining = item.progress.duration - item.progress.position
      if remaining > 0 && remaining.isFinite {
        return "剩余 " + ceil(remaining / 60).formatted() + " 分钟"
      }
      return ClipProgress(item: item).label
    }
    let year = String(item.detail("date").prefix(4))
    if libraryWork {
      var parts = year.isEmpty ? [] : [year]
      if let summary {
        if summary.seasons > 0 { parts.append("\(summary.seasons) 季") }
        if summary.episodes > 0 { parts.append("\(summary.episodes) 集") }
      }
      return parts.joined(separator: " · ")
    }
    if arrival && !item.episode.isEmpty { return "更新至第 " + item.episode + " 集" }
    return item.episode.isEmpty ? year : item.episodeLabel
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 7) {
      Group {
        if resume {
          Rectangle().fill(.primary.opacity(0.06)).aspectRatio(16 / 9, contentMode: .fit)
            .overlay { CinemaImage(client: client, item: item, width: 480) }
        } else {
          PosterCover(client: client, clip: item)
        }
      }
      .overlay(alignment: .topLeading) {
        if saved && !resume {
          Image(systemName: "heart.fill").foregroundStyle(Cinema.accent)
            .accessibilityLabel("已收藏").font(.caption).padding(5)
            .background(.black.opacity(0.7), in: .rect(cornerRadius: 5)).padding(7)
        }
      }
      .overlay(alignment: .topTrailing) {
        if !resume && !item.shelfQuality.isEmpty { badge(item.shelfQuality) }
      }
      .overlay(alignment: .bottomTrailing) {
        if !item.playable {
          badge(item.shelfUnavailable)
        } else if resume {
          badge(caption)
        } else if let status {
          badge(status.rawValue)
        }
      }
      .overlay(alignment: .bottomLeading) {
        if resume, let fraction = ClipProgress(item: item).fraction {
          GeometryReader { proxy in
            Rectangle().fill(Cinema.accent).frame(width: proxy.size.width * fraction)
          }.frame(height: 4).background(.white.opacity(0.28))
            .accessibilityLabel("观看进度").accessibilityValue(fraction.formatted(.percent))
        }
      }
      .clipShape(.rect(cornerRadius: CGFloat(style.radius)))

      VStack(alignment: .leading, spacing: 2) {
        Text(item.title.isEmpty ? item.display : item.title)
          .font(resume ? .headline : .body.weight(.semibold)).lineLimit(resume ? 2 : 1)
        let subtitle =
          resume
          ? [item.episodeLabel, item.shelfTime].filter { !$0.isEmpty }.joined(separator: " · ")
          : caption
        Text(subtitle).font(resume ? .subheadline : (libraryWork ? .caption : .footnote))
          .minimumScaleFactor(libraryWork ? 0.8 : 1)
          .foregroundStyle(.secondary).lineLimit(1, reservesSpace: true)
      }
    }.contentShape(Rectangle())
  }

  private func badge(_ title: String) -> some View {
    MediaBadge(title)
  }
}

// Start the selected item without waiting for a long series to finish paging.
struct DirectPlayback: View {
  let client: PlaybackClient
  let clip: Clip
  var initialMark: PlaybackPoint?
  @State private var episodes: [Clip] = []

  var body: some View {
    PlayerScreen(
      client: client, clip: clip, episodes: episodes.isEmpty ? [clip] : episodes,
      mode: "auto", initialMark: initialMark
    )
    .task(id: clip.id) {
      guard !clip.series.isEmpty else { return }
      do {
        let rows = try await EpisodeSection.load(
          client: client, library: clip.libraryID, clip: clip
        ).rows
        if !Task.isCancelled { episodes = rows }
      } catch {
        guard !Task.isCancelled, let mirror = LibraryMirror.shared else { return }
        if let rows = try? await mirror.episodes(client.address, relativeTo: clip) {
          episodes = rows.sorted { lhs, rhs in
            (Int(lhs.season) ?? 0, Int(lhs.episode) ?? 0, lhs.path)
              < (Int(rhs.season) ?? 0, Int(rhs.episode) ?? 0, rhs.path)
          }
        }
      }
    }
  }
}
