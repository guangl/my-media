import MyMediaUI
import SwiftUI

struct DetailHero<Controls: View>: View {
  @Environment(\.colorScheme) private var scheme
  private var ink: Color {
    scheme == .light ? .black : .white
  }
  let client: PlaybackClient
  let item: Clip
  let episodes: [Clip]
  let position: Double?
  var artworkHeight: CGFloat = 480
  let play: (Bool) -> Void
  @ViewBuilder let controls: () -> Controls

  private var playAction: some View {
    Button {
      play(false)
    } label: {
      #if os(macOS)
        MediaPlayLabel(position.map { "继续播放 · " + clockText($0) } ?? "播放")
      #else
        MediaPlayLabel(position == nil ? "播放" : item.detailPlayTitle(position: position))
      #endif
    }.disabled(!item.playable)
  }

  #if os(macOS)
    @Environment(\.mediaTint) private var custom
    @State private var stacked = false

    @State private var failedBackdrops = Set<URL>()
    private var backdrop: URL? {
      item.availableBackdrop(client, failed: failedBackdrops)
    }

    @ViewBuilder private var artwork: some View {
      if let url = backdrop {
        MediaArtwork(url: url, pixels: 1920) { phase in
          if let image = phase.image {
            banner(image)
          } else if phase.error != nil {
            Color.clear.onAppear { failedBackdrops.insert(url) }
          }
        }
      }
    }

    func banner(_ image: Image) -> some View {
      GeometryReader { proxy in
        let size = proxy.size
        let base = Cinema.surface(scheme)
        image.resizable().scaledToFill()
          .frame(width: size.width, height: size.height, alignment: .top)
          .clipped()
          .overlay {
            LinearGradient(
              stops: [
                .init(color: .clear, location: 0.32),
                .init(color: base.opacity(0.18), location: 0.52),
                .init(color: base.opacity(0.80), location: 0.77),
                .init(color: base, location: 1),
              ], startPoint: .top, endPoint: .bottom)
          }
      }.accessibilityHidden(true).allowsHitTesting(false)
    }

    private var showsPoster: Bool {
      item.hasPoster && (backdrop == nil || item.usesJacket)
    }

    private var identity: some View {
      let title = item.detailWorkTitle
      let fallback = DetailTitle(title: title)
      return VStack(spacing: 16) {
        if showsPoster {
          PosterCover(client: client, clip: item).frame(width: 210)
        }
        if let url = item.detailImage(item.detail("logo"), client: client) {
          MediaArtwork(url: url, pixels: 640) { phase in
            if let image = phase.image {
              image.resizable().scaledToFit().frame(height: 110).accessibilityLabel(title)
                .shadow(color: .black.opacity(0.55), radius: 3, y: 1)
            } else {
              fallback
            }
          }
        } else {
          fallback
        }
        playAction.frame(maxWidth: 280)
        HStack(spacing: 14) {
          controls()
          DownloadButton(client: client, clip: item, episodes: episodes, compact: true)
          ShelfActions(client: client, item: item, episodes: episodes, compact: true)
          if position != nil {
            Button {
              play(true)
            } label: {
              CinemaCircle(title: "从头播放", icon: "arrow.counterclockwise")
            }.disabled(!item.playable)
          }
        }
      }.frame(maxWidth: stacked ? 460 : 280)
    }

    private var descriptionBlock: some View {
      VStack(alignment: .leading, spacing: 14) {
        if item.provider == "av" {
          if let title = item.privateWorkTitle {
            Text(title).font(.headline)
          }
          if !item.detail("movieSeries").isEmpty {
            PrivateSeriesLink(client: client, item: item)
          }
        }
        if !item.detailEpisodeTitle.isEmpty {
          DesktopEpisodeTitle(title: item.detailEpisodeTitle)
        }
        let metadata = [item.detailMetadata, item.detailTags].filter { !$0.isEmpty }
        if !metadata.isEmpty {
          Text(metadata.joined(separator: "   ·   ")).font(.subheadline.weight(.medium))
            .foregroundStyle(ink.opacity(0.74))
        }
        DetailSynopsis(text: item.summary, previewLines: backdrop == nil ? 5 : 2).id(item.id)
        if !item.detailScores.isEmpty {
          HStack(spacing: 16) {
            ForEach(item.detailScores, id: \.source) { score in
              HStack(spacing: 5) {
                if score.source == "LOCAL" || score.source == "评分" {
                  Image(systemName: "star.fill").accessibilityLabel("评分")
                } else {
                  Text(score.source).font(.caption.bold())
                }
                Text(score.value).font(.headline.monospacedDigit())
              }
            }
          }
        }
      }.frame(maxWidth: .infinity, alignment: .leading)
    }
  #endif

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      #if os(macOS)
        let contentTop = backdrop == nil ? 24 : stacked ? 188 : artworkHeight - 182
        let layout =
          stacked
          ? AnyLayout(VStackLayout(spacing: 28))
          : AnyLayout(HStackLayout(alignment: .top, spacing: 36))
        layout {
          identity.padding(.top, showsPoster ? 24 : contentTop)
          descriptionBlock.padding(.top, stacked ? 0 : contentTop)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Cinema.inset)
        .background(alignment: .top) {
          if backdrop == nil {
            LinearGradient(
              colors: [Cinema.fill(custom, scheme: scheme).opacity(0.09), .clear],
              startPoint: .topLeading,
              endPoint: .bottom)
          } else {
            artwork.frame(height: stacked ? 320 : artworkHeight - 12)
          }
        }
        .onGeometryChange(for: Bool.self) {
          $0.size.width < 648 + Cinema.inset * 2
        } action: {
          stacked = $0
        }
      #else
        VStack(spacing: 8) {
          let title = item.detailWorkTitle
          let fallback = DetailTitle(title: title)
          if let url = item.detailImage(item.detail("logo"), client: client) {
            MediaArtwork(url: url, pixels: 640) { phase in
              if let image = phase.image {
                image.resizable().scaledToFit().frame(maxWidth: 240, maxHeight: 78)
                  .accessibilityLabel(title)
              } else {
                fallback
              }
            }
          } else {
            fallback
          }
          if item.provider == "av" {
            if let title = item.privateWorkTitle {
              Text(title).font(.headline)
            }
            if !item.detail("movieSeries").isEmpty {
              PrivateSeriesLink(client: client, item: item)
            }
          }
          if !item.detailEpisodeTitle.isEmpty {
            Text(item.detailEpisodeTitle).font(.headline).lineSpacing(3)
              .fixedSize(horizontal: false, vertical: true)
          }
          if !item.detailMetadata.isEmpty {
            Text(item.detailMetadata).font(.subheadline).foregroundStyle(ink.opacity(0.8))
          }
          if !item.detailTags.isEmpty {
            Text(item.detailTags).font(.subheadline).foregroundStyle(ink.opacity(0.7))
              .lineLimit(2)
          }
          HStack {
            playAction
            if position != nil {
              Button("从头播放") { play(true) }.buttonStyle(MediaButtonStyle(.capsule)).disabled(
                !item.playable)
            }
          }.frame(maxWidth: position == nil ? 300 : 420).padding(.top, 6)
        }.multilineTextAlignment(.center).frame(maxWidth: .infinity)
      #endif
    }.buttonStyle(MediaCardButtonStyle()).foregroundStyle(ink)
      #if os(iOS)
        .padding(.horizontal, Cinema.inset).padding(.top, 224)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
          ZStack {
            CinemaImage(client: client, item: item)
            if scheme == .light {
              LightArtworkFade()
            } else {
              LinearGradient(
                colors: [.clear, Cinema.background.opacity(0.65), Cinema.background],
                startPoint: .init(x: 0.5, y: 0.28), endPoint: .bottom)
            }
          }
        }
      #endif
  }

}

struct DetailTitle: View {
  let title: String
  var body: some View {
    Text(title)
      #if os(macOS)
        .font(.system(size: 24, weight: .bold))
      #else
        .font(.title2.bold())
      #endif
      .lineSpacing(4).multilineTextAlignment(.center)
      .fixedSize(horizontal: false, vertical: true)
  }
}

#if os(macOS)
  struct DesktopEpisodeTitle: View {
    let title: String
    var body: some View {
      Text(title).font(.title2.bold()).lineSpacing(3)
        .fixedSize(horizontal: false, vertical: true)
    }
  }
#endif

extension Clip {
  var detailWorkTitle: String {
    if provider != "av" {
      let name = detail("title")
      if !name.isEmpty { return name }
      if episode.isEmpty { return workLabel }
    }
    return series.isEmpty ? title : series
  }

  var detailEpisodeTitle: String {
    guard !episode.isEmpty else { return "" }
    let seasonName = season == "0" ? "特别篇" : (season.isEmpty ? "" : "第 \(season) 季")
    let number = [seasonName, "第 \(episode) 集"].filter { !$0.isEmpty }.joined(separator: " · ")
    return [number, detail("episodeTitle")].filter { !$0.isEmpty }.joined(separator: " - ")
  }

  var detailMetadata: String {
    return [
      durationLabel ?? "", detailDate, provider == "av" ? "" : detailResolution,
    ]
    .filter { !$0.isEmpty }.joined(separator: "  ·  ")
  }

  private var detailDate: String {
    let airDate = detail("episodeAirDate")
    let value = airDate.isEmpty ? detail("date") : airDate
    let parts = value.split(separator: "-")
    guard parts.count == 3, let year = Int(parts[0]), let month = Int(parts[1]),
      let day = Int(parts[2]), (1...12).contains(month), (1...31).contains(day)
    else { return value }
    return "\(year)年\(month)月\(day)日"
  }

  var detailTags: String {
    let quality = detailResolution.lowercased()
    var labels = [String]()
    for key in ["genres", "tags"] {
      for raw in detail(key).components(separatedBy: CharacterSet(charactersIn: "、,，|;；\n")) {
        let value = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let label = value == "Sci-Fi & Fantasy" ? "科幻奇幻" : value
        guard !label.isEmpty, !labels.contains(label), UUID(uuidString: label) == nil,
          Int(label) == nil, !label.contains("年") || !label.hasSuffix("月"),
          !label.contains("×"), label.lowercased() != quality
        else { continue }
        labels.append(label)
        if labels.count == 4 { return labels.joined(separator: "、") }
      }
    }
    return labels.joined(separator: "、")
  }

  func detailPlayTitle(position: Double?) -> String {
    var title = position == nil ? "播放" : "继续播放"
    if !episode.isEmpty { title += " 第 " + episode + " 集" }
    if let position {
      let timestamp = clockText(position)
      let hours = timestamp.prefix(while: { $0 != ":" })
      let full = hours.count == 1 ? "0" + timestamp : timestamp
      title += " · " + (timestamp.hasPrefix("0:") ? String(timestamp.dropFirst(2)) : full)
    }
    return title
  }
}

extension ClipDetail {
  nonisolated static func artworkHeight(for viewportHeight: CGFloat) -> CGFloat {
    min(560, max(480, (viewportHeight * 0.64).rounded()))
  }
}
