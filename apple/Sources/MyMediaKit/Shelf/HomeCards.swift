import MyMediaUI
import SwiftUI

extension HomeRow {
  func gridColumns(spacing: CGFloat, themeWidth: Int?, compact: Bool) -> [GridItem] {
    if id == .continuing {
      return [GridItem(.adaptive(minimum: 300), spacing: spacing, alignment: .top)]
    }
    return PosterLayout().columns(
      grid: true, spacing: spacing, themeWidth: themeWidth, compact: compact)
  }
}

@MainActor @Observable final class ShelfPlayback {
  struct Selection: Identifiable {
    let clip: Clip
    let localQueue: [Clip]?
    var id: String { clip.id }
  }

  var selection: Selection?

  func present(_ clip: Clip, localQueue: [Clip]? = nil) {
    guard selection == nil, clip.playable else { return }
    selection = Selection(clip: clip, localQueue: localQueue)
  }
}

#if os(iOS)
  // A progress update can remove the launching card before the credits finish.
  // Own the cover above the lazy rows, including when the whole row disappears.
  struct ShelfPlaybackHost: ViewModifier {
    let client: PlaybackClient
    @State private var playback = ShelfPlayback()

    func body(content: Content) -> some View {
      content.environment(playback)
        .fullScreenCover(item: $playback.selection) { selection in
          DirectPlayback(client: client, clip: selection.clip, localQueue: selection.localQueue)
        }
    }
  }
#endif

// The library and search grids also render HomeCards outside the home presentation.
struct ShelfPlayButton<Label: View>: View {
  let client: PlaybackClient
  let clip: Clip
  var localQueue: [Clip]?
  @ViewBuilder let label: () -> Label
  #if os(iOS)
    @Environment(ShelfPlayback.self) private var playback: ShelfPlayback?
  #endif

  var body: some View {
    #if os(iOS)
      if let playback {
        Button {
          playback.present(clip, localQueue: localQueue)
        } label: {
          label()
        }
      } else {
        standalone
      }
    #else
      standalone
    #endif
  }

  private var standalone: some View {
    PlaybackLink {
      DirectPlayback(client: client, clip: clip, localQueue: localQueue)
    } label: {
      label()
    }
  }
}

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
  var estimates: [String: WatchTime] = [:]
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
        columns: row.gridColumns(
          spacing: CGFloat(style.spacing), themeWidth: style.posterWidth, compact: compact),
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
      }.buttonStyle(MediaCardButtonStyle())
    }
    let arrival = library == nil && row.id == .recent
    let seasons =
      arrival
      ? Dictionary(
        store.data.recentSeasons.map { ($0.itemID, $0) }, uniquingKeysWith: { first, _ in first }
      ) : [:]
    ForEach(items, id: \.id) { clip in
      let resume = row.id == .continuing
      let summary = ViewingChanges.shared.summary(store.client.address, clip, summaries[clip.id])
      let tile = HomeTile(
        item: clip, client: store.client, resume: resume,
        estimate: estimates[clip.id], arrival: arrival, seasonInfo: seasons[clip.id],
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
        if ["music", "novel", "comic"].contains(clip.libraryKind) {
          NavigationLink {
            LocalIndex(
              client: store.client, library: clip.libraryID, item: clip, kind: clip.libraryKind,
              related: items)
          } label: {
            tile
          }
        } else if row.startsPlayback(clip) {
          ShelfPlayButton(client: store.client, clip: clip) { tile }
        } else {
          NavigationLink {
            ClipDetail(
              client: store.client, library: clip.libraryID, clip: clip,
              entry: library == nil ? row.episodeEntry : .work
            )
            .homeDetailReturn()
          } label: {
            tile
          }
        }
      }.buttonStyle(MediaCardButtonStyle()).id(clip.id)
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
  var estimate: WatchTime?
  var arrival = false
  var seasonInfo: RecentSeason?
  var libraryWork = false
  var summary: WorkSummary?
  var status: LibraryViewingStatus?
  var saved = false
  var caption: String {
    if resume {
      if let estimate { return estimate.label }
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
    if arrival, let info = seasonInfo, let latest = UInt32(item.episode), latest > 0 {
      let prefix =
        EpisodeSection(id: item.season.isEmpty ? "1" : item.season, items: []).title + " · "
      if info.available == latest {
        if info.total == latest { return prefix + "全 \(latest) 集" }
        if info.total > latest { return prefix + "更新至第 \(latest) 集" }
      }
      return prefix + "第 \(latest) 集"
    }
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
          Image(systemName: "heart.fill").foregroundStyle(Cinema.link(style.tint, scheme: .dark))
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
          MediaProgress(fraction, overlay: true)
        }
      }
      .clipShape(.rect(cornerRadius: CGFloat(style.radius)))

      VStack(alignment: .leading, spacing: 2) {
        Text(item.workLabel.isEmpty ? item.display : item.workLabel)
          .font(resume ? .headline : .body.weight(.semibold))
          .lineLimit(resume ? 2 : 1, reservesSpace: resume)
        let subtitle =
          resume
          ? [item.episodeLabel, item.shelfTime].filter { !$0.isEmpty }.joined(separator: " · ")
          : caption
        Text(subtitle).font(resume ? .subheadline : (libraryWork ? .caption : .footnote))
          .minimumScaleFactor(libraryWork || arrival ? 0.8 : 1)
          .foregroundStyle(.secondary).lineLimit(1, reservesSpace: true)
      }
    }
    .fixedSize(horizontal: false, vertical: resume)
    .contentShape(Rectangle())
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
  var localQueue: [Clip]?
  var body: some View {
    PlayerScreen(
      client: client, clip: clip, episodes: localQueue ?? [clip], mode: "auto",
      initialMark: initialMark, lookupMovieSet: localQueue == nil, exactVersion: localQueue != nil,
      paged: localQueue == nil && clip.supportsEpisodes)
  }
}
