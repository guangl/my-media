import Foundation

struct WatchTime: Equatable {
  let seconds: Double
  let rate: Double

  @MainActor init?(_ clip: Clip, server: String, back: Int, defaults: UserDefaults = .standard) {
    let saved = clip.progress
    let duration =
      saved.duration.isFinite && saved.duration > 0 ? saved.duration : clip.measuredSeconds
    guard clip.playable, !saved.watched, duration.isFinite, saved.position.isFinite,
      saved.position >= 0, saved.position < duration
    else { return nil }
    let start = PlayerModel.startPosition(saved.position, back: back, fromStart: false)
    rate = TrackPreferences(clip, server: server, defaults: defaults).rate
    seconds = (duration - start) / rate
    guard seconds.isFinite, seconds > 0 else { return nil }
  }

  var label: String {
    let minutes = (seconds / 60).rounded(.up).formatted()
    return rate.formatted() + "× · 约 " + minutes + " 分钟"
  }
}

struct ContinuingFilter: Equatable {
  enum Order: String, CaseIterable {
    case recent = "最近观看"
    case shortest = "用时最短"
    case longest = "用时最长"
  }

  var search = ""
  var minutes: Int?
  var order = Order.recent

  func results(in items: [Clip], estimates: [String: WatchTime]) -> [Clip] {
    let terms = ShelfSearch(search)
    let matches = items.filter { item in
      if let minutes {
        guard let time = estimates[item.id], time.seconds <= Double(minutes) * 60 else {
          return false
        }
      }
      return terms.matches(item)
    }
    guard order != .recent else { return matches }
    // Preserve the server's recency order for ties. Unknown runtimes always come last.
    return matches.sorted { left, right in
      guard let lhs = estimates[left.id] else { return false }
      guard let rhs = estimates[right.id] else { return true }
      return order == .shortest ? lhs.seconds < rhs.seconds : lhs.seconds > rhs.seconds
    }
  }
}
