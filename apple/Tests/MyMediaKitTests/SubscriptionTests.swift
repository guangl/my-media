import Foundation
import Testing

@testable import MyMediaKit

@Test func subscriptionTitlePreservesDirectoryAndNumbers() throws {
  let json = #"{"title":"1984 (2026) [tmdbid=7]","feeds":[],"bgm":7,"day":0,"total":0}"#
  let value = try JSONDecoder().decode(SubscriptionShow.self, from: Data(json.utf8))
  #expect(value.displayTitle == "1984")
  #expect(value.title == "1984 (2026) [tmdbid=7]")
}

@Test func subscriptionTitleSeasonBoundary() {
  let schedule = AirSchedule(now: Date(timeIntervalSince1970: 1_798_214_400))
  #expect(schedule.label(0) == "2026 秋季")
  #expect(schedule.label(1) == "2027 冬季")
  #expect(schedule.weekday(0) == 6)
  #expect(schedule.number(6) == "01")
}
