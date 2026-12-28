import MyMediaUI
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
  @State private var failedAnchor = ""

  static func rowTitle(_ row: Clip) -> String {
    guard !row.episode.isEmpty else { return row.episodeCaption }
    return PlayerChoice.episodeTitle(number: row.episode, name: row.detail("episodeTitle"))
  }

  static func rowInk(current: Bool) -> Color {
    current ? MediaPalette.accent : .white
  }

  private var choices: [Clip] {
    guard !loaded.isEmpty else { return rows }
    return EpisodeSection.group(loaded).flatMap { $0.representatives(currentID: current) }
      .filter(\.playable)
  }
  @State private var season: String?

  var body: some View {
    let rows = choices
    let seasons =
      window.seasons.isEmpty
      ? rows.reduce(into: [String]()) {
        if !$0.contains($1.season) { $0.append($1.season) }
      } : window.seasons.map(\.season)
    let selected = season ?? rows.first { $0.id == current }?.season ?? ""
    ScrollViewReader { scroll in
      let filtered = rows.filter { $0.season == selected }
      PlayerOptionsList(title: "选集") {
        if seasons.count > 1 {
          Menu {
            ForEach(seasons, id: \.self) { value in
              Button(value.isEmpty ? "其他" : "第 \(value) 季") {
                guard value != selected else { return }
                if let target = window.seasons.first(where: { $0.season == value }) {
                  pending = "start:" + target.firstID
                  loaded = []
                }
                season = value
              }
            }
          } label: {
            HStack {
              Text(selected.isEmpty ? "其他" : "第 \(selected) 季")
              Spacer()
              Image(systemName: "chevron.up.chevron.down")
            }.padding(.horizontal, 12).frame(minHeight: 46)
          }.buttonStyle(.plain)
          PlayerMenuDivider()
        }
        LazyVStack(spacing: 0) {
          ForEach(filtered, id: \.id) { row in
            PlayerChoice(title: Self.rowTitle(row), selected: row.id == current, titleLines: 1) {
              select(row)
            }.foregroundStyle(Self.rowInk(current: row.id == current))
          }
        }
        if !pending.isEmpty {
          MediaLoading()
        } else if !failedAnchor.isEmpty {
          PlayerChoice(title: "重新加载") { pending = failedAnchor }
        }
      }.onAppear { scroll.scrollTo(current, anchor: .center) }
        .onChange(of: loaded.isEmpty) { _, empty in
          if !empty { scroll.scrollTo(current, anchor: .center) }
        }
    }.foregroundStyle(.white).environment(\.colorScheme, .dark)
      .onAppear { if source != nil { pending = current } }
      .task(id: pending) {
        let anchor = pending
        guard let source, !anchor.isEmpty else { return }
        defer { if pending == anchor { pending = "" } }
        do {
          let page = try await EpisodeWindow.fetch(
            client, library: source.libraryID, clip: source, anchor: anchor, fillSeason: true)
          guard !Task.isCancelled, pending == anchor else { return }
          failedAnchor = ""
          if anchor.hasPrefix("start:") && !loaded.isEmpty {
            let count = loaded.count
            window.extend(page, at: anchor, rows: &loaded)
            guard loaded.count > count else {
              failedAnchor = anchor
              return
            }
          } else {
            window.replace(page)
            loaded = page.items
            season = loaded.first(where: { $0.id == anchor || "start:" + $0.id == anchor })?.season
          }
          if let season {
            pending = window.nextSeasonPage(for: season, rows: loaded)
          }
        } catch { if !Task.isCancelled { failedAnchor = anchor } }
      }
  }
}

extension EpisodeWindow {
  // The last window can contain just the current episode and a few neighbors.
  // Continue even when every row fits and no scroll visibility event will fire.
  func nextSeasonPage(for season: String, rows: [Clip]) -> String {
    guard let target = seasons.first(where: { $0.season == season }) else { return "" }
    let items = rows.filter { $0.season == season }
    let section = EpisodeSection(id: season, items: items)
    guard !items.isEmpty, section.representatives(currentID: "").count < Int(target.count)
    else { return "" }
    if rows.first?.season == season, !previous.isEmpty,
      !items.contains(where: { $0.id == target.firstID })
    {
      return previous
    }
    return rows.last?.season == season ? following : ""
  }
}
