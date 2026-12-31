import Foundation

struct ShelfSearch {
  private let terms: [(word: String, number: EpisodeNumber?)]
  var isEmpty: Bool { terms.isEmpty }

  init(_ query: String) {
    terms = EpisodeNumber.terms(in: query)
  }

  func matches(_ clip: Clip) -> Bool {
    guard !isEmpty else { return true }
    let name = [clip.series, clip.title, clip.detail("episodeTitle")].joined(separator: " ")
    return terms.allSatisfy { word, number in
      if name.localizedStandardContains(word) { return true }
      guard let number, number.episode == Int(clip.episode) else { return false }
      return number.season == nil || number.season == Int(clip.season)
    }
  }
}

extension Clip {
  var cinemaMetadata: String {
    [String(detail("date").prefix(4)), detailTags].filter { !$0.isEmpty }.joined(separator: "  ·  ")
  }
}

extension Clip {
  var shelfTime: String {
    guard !progress.watched, progress.position.isFinite, progress.position > 0 else { return "" }
    let time = clockText(progress.position)
    if time.hasPrefix("0:") { return String(time.dropFirst(2)) }
    return time.count == 7 ? "0" + time : time
  }

  var shelfUnavailable: String {
    if !reason.isEmpty { return reason }
    return state == "offline" ? "媒体离线" : "暂不可播"
  }

  var shelfPlayTitle: String {
    guard playable else { return shelfUnavailable }
    let episodeText = episode.isEmpty ? "" : "第 " + episode + " 集"
    let action = shelfTime.isEmpty ? "播放" : "继续播放"
    let title = [action, episodeText].filter { !$0.isEmpty }.joined(separator: " ")
    return shelfTime.isEmpty ? title : title + " · " + shelfTime
  }
}
