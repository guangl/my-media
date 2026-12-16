import SwiftUI

struct DetailHero: View {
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
      Label(
        item.detailPlayTitle(position: position),
        systemImage: "play.fill"
      )
      .font(.headline).lineLimit(2).minimumScaleFactor(0.75).foregroundStyle(.black)
      #if os(macOS)
        .padding(.horizontal, 20).frame(minHeight: 42).background(.white, in: Capsule())
      #else
        .frame(maxWidth: .infinity, minHeight: 44)
        .glassEffect(.regular.tint(.white.opacity(0.85)).interactive(), in: Capsule())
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
          Text(item.series.isEmpty ? item.title : item.series)
            .font(.title.bold()).lineLimit(2).minimumScaleFactor(0.75)
          if !item.detailMetadata.isEmpty {
            Text(item.detailMetadata).font(.subheadline).foregroundStyle(.white.opacity(0.8))
          }
          if !item.detail("genres").isEmpty {
            Text(item.detail("genres")).font(.subheadline).foregroundStyle(.white.opacity(0.7))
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
    }.buttonStyle(.plain).foregroundStyle(.white)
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
            LinearGradient(
              colors: [.clear, Cinema.background.opacity(0.65), Cinema.background],
              startPoint: .init(x: 0.5, y: 0.28), endPoint: .bottom)
          #endif
        }
      }
      #if os(macOS)
        .clipShape(.rect(cornerRadius: 20)).padding(.horizontal, Cinema.inset)
      #endif
  }

}

extension Clip {
  var detailMetadata: String {
    [episodeDuration == "时长未知" ? "" : episodeDuration, detail("date"), detail("resolution")]
      .filter { !$0.isEmpty }.joined(separator: "  ·  ")
  }

  var episodeDuration: String {
    let fields = technical.split(separator: " ")
    var seconds = progress.duration
    if seconds <= 0, let index = fields.firstIndex(of: "秒"), index > 0 {
      seconds = Double(fields[index - 1]) ?? 0
    }
    guard seconds > 0, seconds.isFinite else { return "时长未知" }
    return String(max(1, Int(min(seconds, 31_536_000) / 60))) + " 分钟"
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
