import SwiftUI

struct DetailHero: View {
  @Environment(\.colorScheme) private var scheme
  private var ink: Color {
    #if os(iOS)
      scheme == .light ? .black : .white
    #else
      .white
    #endif
  }
  let client: PlaybackClient
  let item: Clip
  let episodes: [Clip]
  let position: Double?
  let play: (Bool) -> Void
  @State private var expanded = false

  private var playAction: some View {
    Button {
      play(false)
    } label: {
      Group {
        #if os(macOS)
          Label(item.detailPlayTitle(position: position), systemImage: "play.fill")
        #else
          Text(position == nil ? "播放" : item.detailPlayTitle(position: position))
        #endif
      }
      .font(.headline).lineLimit(2).minimumScaleFactor(0.75)
      #if os(macOS)
        .foregroundStyle(.black).padding(.horizontal, 20).frame(minHeight: 42).background(
          .white, in: Capsule())
      #else
        .frame(maxWidth: .infinity, minHeight: 44)
        .foregroundStyle(scheme == .light ? .white : .black)
        .glassEffect(.regular.tint(ink.opacity(0.9)).interactive(), in: Capsule())
      #endif
    }.disabled(!item.playable).opacity(item.playable ? 1 : 0.5)
  }

  private var actions: some View {
    ShelfActions(client: client, item: item, episodes: episodes, compact: true)
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      #if os(macOS)
        if !item.detail("rating").isEmpty {
          Label(item.detail("rating"), systemImage: "star.fill").foregroundStyle(.yellow)
        }
        Text(item.series.isEmpty ? item.title : item.series)
          .font(.system(size: 40, weight: .bold)).lineLimit(2).minimumScaleFactor(0.65)
        if !item.cinemaMetadata.isEmpty {
          Text(item.cinemaMetadata).font(.subheadline).lineLimit(2)
        }
        if !item.detail("summary").isEmpty {
          Button {
            expanded.toggle()
          } label: {
            Text(item.detail("summary")).lineSpacing(4).lineLimit(expanded ? nil : 2)
              .multilineTextAlignment(.leading)
          }.help(expanded ? "收起简介" : "展开简介")
        }
        if !item.detail("directors").isEmpty {
          Text("导演　" + item.detail("directors")).font(.caption).lineLimit(1)
        }
        HStack(spacing: 10) {
          playAction
          if position != nil {
            Button("从头播放") {
              play(true)
            }
            .padding(.horizontal, 14).frame(height: 42).background(.thinMaterial, in: Capsule())
            .disabled(!item.playable)
          }
          actions
        }
      #else
        VStack(spacing: 8) {
          let title = item.series.isEmpty ? item.title : item.series
          let fallback = Text(title).font(.title2.bold()).lineLimit(2).minimumScaleFactor(0.75)
          if let url = item.detailImage(item.detail("logo"), client: client) {
            AsyncImage(url: url) { phase in
              if let image = phase.image {
                image.resizable().scaledToFit().accessibilityLabel(title)
              } else {
                fallback
              }
            }.frame(height: 78).frame(maxWidth: 240)
          } else {
            fallback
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
      #if os(macOS)
        .frame(maxWidth: 560, alignment: .leading).padding(38)
        .frame(maxWidth: .infinity, minHeight: 330, alignment: .leading)
      #else
        .padding(.horizontal, Cinema.inset).padding(.top, 224)
        .frame(maxWidth: .infinity, alignment: .leading)
      #endif
      .background {
        ZStack {
          CinemaImage(client: client, item: item)
          #if os(macOS)
            LinearGradient(
              colors: [Cinema.background, Cinema.background.opacity(0.76), .clear],
              startPoint: .leading, endPoint: .trailing)
          #else
            if scheme == .light {
              LightArtworkFade()
            } else {
              LinearGradient(
                colors: [.clear, Cinema.background.opacity(0.65), Cinema.background],
                startPoint: .init(x: 0.5, y: 0.28), endPoint: .bottom)
            }
          #endif
        }
      }
      #if os(macOS)
        .clipShape(.rect(cornerRadius: 20)).padding(.horizontal, Cinema.inset)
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
      duration == "时长未知" ? "" : duration, detailDate, detail("classification"), detailResolution,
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
