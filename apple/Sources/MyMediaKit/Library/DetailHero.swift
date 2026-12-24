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
      Group {
        #if os(macOS)
          Label(
            position.map { "继续播放 · " + clockText($0) } ?? "播放", systemImage: "play.fill")
        #else
          Text(position == nil ? "播放" : item.detailPlayTitle(position: position))
        #endif
      }
      .font(.headline).lineLimit(2).minimumScaleFactor(0.75)
      #if os(macOS)
        .foregroundStyle(scheme == .light ? .white : .black).frame(
          maxWidth: .infinity,
          minHeight: 42
        ).background(
          ink, in: Capsule())
      #else
        .frame(maxWidth: .infinity, minHeight: 44)
        .foregroundStyle(scheme == .light ? .white : .black)
        .glassEffect(.regular.tint(ink.opacity(0.9)).interactive(), in: Capsule())
      #endif
    }.disabled(!item.playable).opacity(item.playable ? 1 : 0.5)
  }

  #if os(macOS)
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

    private var identity: some View {
      let title = item.series.isEmpty ? item.title : item.series
      let fallback = Text(title).font(.system(size: 26, weight: .bold))
        .multilineTextAlignment(.center).lineLimit(3).minimumScaleFactor(0.68)
      return VStack(spacing: 16) {
        if item.hasPoster && (backdrop == nil || item.usesJacket) {
          PosterCover(client: client, clip: item).frame(width: 210)
        }
        if let url = item.detailImage(item.detail("logo"), client: client) {
          MediaArtwork(url: url, pixels: 640) { phase in
            if let image = phase.image {
              image.resizable().scaledToFit().accessibilityLabel(title)
                .shadow(color: .black.opacity(0.55), radius: 3, y: 1)
            } else {
              fallback
            }
          }.frame(height: 110)
        } else {
          fallback
        }
        playAction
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
      }.frame(maxWidth: 280)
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
          Text(item.detailEpisodeTitle).font(.title2.bold()).lineLimit(3)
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
        let layout =
          stacked
          ? AnyLayout(VStackLayout(spacing: 28))
          : AnyLayout(HStackLayout(alignment: .top, spacing: 36))
        layout {
          identity
          descriptionBlock
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Cinema.inset)
        .padding(
          .top,
          backdrop == nil || item.usesJacket ? 24 : stacked ? 188 : artworkHeight - 182
        )
        .background(alignment: .top) {
          if backdrop == nil {
            LinearGradient(
              colors: [Color.accentColor.opacity(0.09), .clear], startPoint: .topLeading,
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
          let title = item.series.isEmpty ? item.title : item.series
          let fallback = Text(title).font(.title2.bold()).lineLimit(2).minimumScaleFactor(0.75)
          if let url = item.detailImage(item.detail("logo"), client: client) {
            MediaArtwork(url: url, pixels: 640) { phase in
              if let image = phase.image {
                image.resizable().scaledToFit().accessibilityLabel(title)
              } else {
                fallback
              }
            }.frame(height: 78).frame(maxWidth: 240)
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
            Text(item.detailEpisodeTitle).font(.subheadline.weight(.semibold)).lineLimit(2)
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
              Button("从头播放") { play(true) }.padding(.horizontal, 12).frame(height: 44)
                .glassEffect(.regular.interactive(), in: Capsule()).disabled(!item.playable)
            }
          }.frame(maxWidth: position == nil ? 300 : 420).padding(.top, 6)
        }.multilineTextAlignment(.center).frame(maxWidth: .infinity)
      #endif
    }.buttonStyle(.plain).foregroundStyle(ink)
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

extension Clip {
  var detailEpisodeTitle: String {
    guard !episode.isEmpty else { return "" }
    let seasonName = season == "0" ? "特别篇" : (season.isEmpty ? "" : "第 \(season) 季")
    let number = [seasonName, "第 \(episode) 集"].filter { !$0.isEmpty }.joined(separator: " · ")
    return [number, detail("episodeTitle")].filter { !$0.isEmpty }.joined(separator: " - ")
  }

  var detailMetadata: String {
    let duration = episodeDuration
    return [
      duration == "时长未知" ? "" : duration, detailDate, provider == "av" ? "" : detailResolution,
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

  private var detailResolution: String {
    if !videoResolution.isEmpty {
      return ["4k", "sd"].contains(videoResolution) ? videoResolution.uppercased() : videoResolution
    }
    let text = (detail("resolution") + " " + technical).lowercased()
    let tokens = Set(text.components(separatedBy: CharacterSet.alphanumerics.inverted))
    for value in ["4320p", "2160p", "4k", "1440p", "1080p", "720p", "576p", "480p", "sd"]
    where tokens.contains(value) {
      return value == "4k" || value == "sd" ? value.uppercased() : value
    }
    let compact = text.replacingOccurrences(of: " ", with: "").replacingOccurrences(
      of: "×", with: "x")
    for height in [4320, 2160, 1440, 1080, 720, 576, 480]
    where compact.contains("x" + String(height)) {
      return "\(height)p"
    }
    return ""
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

  var episodeDuration: String {
    if measuredSeconds.isFinite, measuredSeconds > 0 {
      return String(max(1, Int((min(measuredSeconds, 31_536_000) / 60).rounded()))) + " 分钟"
    }
    let fields = technical.split(separator: " ")
    var seconds = progress.duration
    if let index = fields.firstIndex(of: "秒"), index > 0,
      let measured = Double(fields[index - 1]), measured.isFinite, measured > 0
    {
      seconds = measured
    }
    guard seconds > 0, seconds.isFinite else { return "时长未知" }
    return String(max(1, Int((min(seconds, 31_536_000) / 60).rounded()))) + " 分钟"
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
