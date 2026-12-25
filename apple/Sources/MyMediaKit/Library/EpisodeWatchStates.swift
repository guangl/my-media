import Foundation
import MyMediaAPI

struct EpisodeWatchStates {
  private(set) var season: Set<Bool> = []
  private(set) var series: Set<Bool> = []

  init(_ episodes: [Clip], current: Clip, watched: Bool, totals: [EpisodeWindow.Season] = []) {
    if !totals.isEmpty {
      for group in totals {
        var states = Set<Bool>()
        if group.watched > 0 { states.insert(true) }
        if group.watched < group.count { states.insert(false) }
        if group.season == current.season { season = states }
        if totals.count > 1 { series.formUnion(states) }
      }
      return
    }
    guard !current.series.isEmpty else { return }
    for episode in episodes {
      let state = episode.id == current.id ? watched : episode.progress.watched
      series.insert(state)
      if episode.season == current.season { season.insert(state) }
    }
    if !episodes.contains(where: { $0.season != current.season }) { series.removeAll() }
  }
}
