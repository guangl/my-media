import SwiftUI

struct PlaybackQueueView: View {
  let client: PlaybackClient
  let rows: [Clip]
  let current: String
  let select: (Clip) -> Void
  @State private var season: String?
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    let seasons = rows.reduce(into: [String]()) {
      if !$0.contains($1.season) { $0.append($1.season) }
    }
    let selected = season ?? rows.first { $0.id == current }?.season ?? ""
    NavigationStack {
      ScrollViewReader { scroll in
        List(rows.filter { $0.season == selected }, id: \.id) { row in
          Button {
            select(row)
          } label: {
            HStack {
              if row.id == current {
                Image(systemName: "speaker.wave.2.fill").accessibilityLabel("正在播放")
              }
              Text(row.display).lineLimit(2)
              Spacer()
              if row.downloaded(on: client) {
                Image(systemName: "arrow.down.circle.fill").accessibilityLabel("已下载")
              }
              if row.progress.watched {
                Text("已看")
              } else if row.progress.position > 0 {
                Text(clockText(row.progress.position))
              }
            }.foregroundStyle(row.id == current ? Color.accentColor : .primary)
          }
        }.onAppear { scroll.scrollTo(current, anchor: .center) }
      }
      .navigationTitle("播放队列")
      .toolbar {
        if seasons.count > 1 {
          Menu(selected.isEmpty ? "其他" : "第 \(selected) 季") {
            ForEach(seasons, id: \.self) { value in
              Button(value.isEmpty ? "其他" : "第 \(value) 季") { season = value }
            }
          }
        }
        Button("完成") { dismiss() }
      }
    }
  }
}
