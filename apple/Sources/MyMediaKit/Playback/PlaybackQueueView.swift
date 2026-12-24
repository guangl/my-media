import SwiftUI

struct PlaybackQueueView: View {
  let client: PlaybackClient
  let rows: [Clip]
  let current: String
  var source: Clip?
  let select: (Clip) -> Void
  @State private var window = EpisodeWindow()
  @State private var loaded: [Clip] = []
  @State private var pending = ""
  @State private var failed = false

  private var choices: [Clip] {
    guard !loaded.isEmpty else { return rows }
    return EpisodeSection.group(loaded).flatMap { $0.representatives(currentID: current) }
      .filter(\.playable)
  }
  @State private var season: String?
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    let rows = choices
    let seasons =
      window.seasons.isEmpty
      ? rows.reduce(into: [String]()) {
        if !$0.contains($1.season) { $0.append($1.season) }
      } : window.seasons.map(\.season)
    let selected = season ?? rows.first { $0.id == current }?.season ?? ""
    NavigationStack {
      ScrollViewReader { scroll in
        List {
          if loaded.first?.season == selected && !window.previous.isEmpty {
            Button("加载之前的集数") { pending = window.previous }
          }
          ForEach(rows.filter { $0.season == selected }, id: \.id) { row in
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
            .onScrollVisibilityChange { visible in
              guard visible, pending.isEmpty, !failed else { return }
              pending = window.prefetch(row.id, in: loaded)
            }
          }
          if loaded.last?.season == selected && !window.following.isEmpty {
            Button("加载后续集数") { pending = window.following }
          }
        }.onAppear { scroll.scrollTo(current, anchor: .center) }
      }
      .navigationTitle("播放队列")
      .safeAreaInset(edge: .bottom) {
        if failed { Button("重新加载") { pending = current } }
      }
      .toolbar {
        if seasons.count > 1 {
          Menu(selected.isEmpty ? "其他" : "第 \(selected) 季") {
            ForEach(seasons, id: \.self) { value in
              Button(value.isEmpty ? "其他" : "第 \(value) 季") {
                guard value != selected else { return }
                if let target = window.seasons.first(where: { $0.season == value }) {
                  pending = target.firstID
                } else {
                  season = value
                }
              }
            }
          }
        }
        Button("完成") { dismiss() }
      }
    }
    #if os(macOS)
      .frame(minWidth: 340, minHeight: 420)
    #endif
    .onAppear { if source != nil { pending = current } }
    .task(id: pending) {
      let anchor = pending
      guard let source, !anchor.isEmpty else { return }
      defer { if pending == anchor { pending = "" } }
      do {
        let page = try await EpisodeWindow.fetch(
          client, library: source.libraryID, clip: source, anchor: anchor, fillSeason: true)
        guard !Task.isCancelled, pending == anchor else { return }
        failed = false
        if anchor.hasPrefix("start:") {
          window.extend(page, at: anchor, rows: &loaded)
        } else {
          window.replace(page)
          loaded = page.items
          season = loaded.first(where: { $0.id == anchor })?.season
        }
      } catch { if !Task.isCancelled { failed = true } }
    }
  }
}
