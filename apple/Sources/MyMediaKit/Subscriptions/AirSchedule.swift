import Foundation

struct AirSchedule {
  static let clock: Calendar = {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(secondsFromGMT: 28800)!
    return calendar
  }()
  private static let days = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]

  static func weekdayLabel(_ weekday: Int) -> String {
    guard (1...days.count).contains(weekday) else { return "" }
    return days[weekday - 1]
  }

  let now: Date
  var quarter: Int {
    Self.clock.component(.year, from: now) * 4 + (Self.clock.component(.month, from: now) - 1) / 3
  }
  func label(_ offset: Int) -> String {
    let key = quarter + offset
    return "\(key/4) " + ["冬", "春", "夏", "秋"][key % 4] + "季"
  }
  func date(_ offset: Int) -> Date { now.addingTimeInterval(Double(offset) * 86400) }
  func weekday(_ offset: Int) -> Int {
    (Self.clock.component(.weekday, from: date(offset)) + 5) % 7 + 1
  }
  func number(_ offset: Int) -> String {
    String(format: "%02d", Self.clock.component(.day, from: date(offset)))
  }
  var time: String {
    String(
      format: "%02d:%02d", Self.clock.component(.hour, from: now),
      Self.clock.component(.minute, from: now))
  }
}

/// Keep the provider order on the poster wall. Only the daily schedule is sorted.
struct AirListings: Sendable {
  let shows: [SubscriptionShow]
  private let days: [Int: [SubscriptionShow]]

  init(_ shows: [SubscriptionShow] = []) {
    self.shows = shows
    days = Dictionary(grouping: shows, by: \.day).mapValues { day in
      day.sorted { ($0.airTime ?? "99") < ($1.airTime ?? "99") }
    }
  }

  func on(_ weekday: Int) -> [SubscriptionShow] {
    days[weekday] ?? []
  }
}

struct AirProgress {
  let timed: Int
  let played: Int
  let next: SubscriptionShow?

  // Daily entries are sorted by time, with unknown slots last.
  func upcomingFirst(_ entries: [SubscriptionShow]) -> [SubscriptionShow] {
    Array(entries.dropFirst(played)) + entries.prefix(played)
  }

  init(_ entries: [SubscriptionShow], today: Bool, clock: String) {
    var timed = 0
    var played = 0
    var next: SubscriptionShow?
    for show in entries {
      guard let time = show.airTime else { continue }
      timed += 1
      if today && time <= clock {
        played += 1
      } else if next == nil {
        next = show
      }
    }
    self.timed = timed
    self.played = played
    self.next = next
  }
}
