import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import SwiftUI
#endif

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
  #expect(AirSchedule.weekdayLabel(schedule.weekday(1)) == "周日")
  #expect(AirSchedule.weekdayLabel(schedule.weekday(2)) == "周一")
  #expect(AirSchedule.weekdayLabel(0).isEmpty)
  #expect(schedule.number(6) == "01")
}

@Test func subscriptionStateIndexesByKindAndKeepsTheServiceKeys() throws {
  let json = """
    {"items":[
      {"id":"show","title":"Test","image":"https://lain.bgm.tv/a",
       "typeName":"番剧","status":"已暂停","progress":"1/2","updated":0},
      {"id":"film","title":"电影","image":"https://lain.bgm.tv.invalid/a",
       "typeName":"电影","status":"已完成","progress":"1/1","updated":0}],
     "shows":{"show":{"kind":"anime","title":"Test","bgm":42,"day":6,"total":2,"enabled":false},
              "film":{"kind":"movie","title":"电影","bgm":42,"day":0,"total":1}},
     "kinds":["anime","movie"],"status":{},"preview":true,"live":false,
     "jobs":{"source":{"title":"Test","state":"完成","progress":1,"tag":"source","at":789}}}
    """
  let snapshot = try JSONDecoder().decode(SubscriptionSnapshot.self, from: Data(json.utf8))
  let library = SubscriptionLibrary(snapshot)
  let show = try #require(snapshot.shows["show"])
  #expect(library.key(for: show, kind: .anime) == "show")
  #expect(library.key(for: show, kind: .movie) == "film")
  #expect(library.key(for: show, kind: .music) == nil)
  #expect(show.enabled == false)
  #expect(library.matching(type: "番剧", status: "已暂停", text: "test").map(\.id) == ["show"])
  #expect(library.matching(type: "", status: "", text: "").map(\.id) == ["show", "film"])
  #expect(snapshot.items[0].thumbnail?.host == "lain.bgm.tv")
  #expect(snapshot.items[1].thumbnail == nil)
  #expect(snapshot.jobs["source"]?.timestamp == 789)
  let request = SubscriptionRequest(kind: "anime", query: "Test", season: 8105)
  let encoded =
    try JSONSerialization.jsonObject(with: JSONEncoder().encode(request)) as? [String: Any]
  #expect(encoded?["q"] as? String == "Test")
  #expect(encoded?["query"] == nil)
  #expect(encoded?["season"] as? Int == 8105)
}

@Test func subscriptionDayOrderAndBroadcastBoundary() {
  let shows = [
    SubscriptionShow(title: "A", bgm: 1, day: 6, total: 1),
    SubscriptionShow(title: "B", bgm: 2, airTime: "22:00", day: 6, total: 1),
    SubscriptionShow(title: "C", bgm: 3, airTime: "08:00", day: 6, total: 1),
    SubscriptionShow(title: "D", bgm: 4, airTime: "08:00", day: 6, total: 1),
    SubscriptionShow(title: "E", bgm: 5, airTime: "00:00", day: 7, total: 1),
  ]
  let listings = AirListings(shows)
  #expect(listings.shows.map(\.bgm) == [1, 2, 3, 4, 5])
  #expect(listings.on(6).map(\.bgm) == [3, 4, 2, 1])
  #expect(listings.on(1).isEmpty)
  let today = AirProgress(listings.on(6), today: true, clock: "08:00")
  #expect(today.upcomingFirst(listings.on(6)).map(\.bgm) == [2, 1, 3, 4])
  #expect(today.played == 2 && today.timed == 3 && today.next?.bgm == 2)
  let tomorrow = AirProgress(listings.on(7), today: false, clock: "23:30")
  #expect(tomorrow.played == 0 && tomorrow.next?.bgm == 5)
  #expect(AirProgress(listings.on(6), today: true, clock: "22:01").next == nil)
}

#if os(macOS)
  @Test @MainActor func subscriptionCalendarRecoversTheSameSeasonAfterDisconnect() async throws {
    let fixture = SubscriptionFixture()
    fixture.disconnectNext = "discover"
    let request = SubscriptionRequest(kind: "anime", query: "", season: 8108)
    let result = try await fixture.service.discover(request)
    #expect(result.shows.count == 2)
    #expect(fixture.requests("discover").compactMap { $0["season"] as? Int } == [8108, 8108])
  }

  @Test @MainActor func subscriptionDisconnectDoesNotReplaySearchOrSave() async throws {
    let fixture = SubscriptionFixture()
    fixture.disconnectNext = "discover"
    await #expect(throws: URLError.self) {
      try await fixture.service.discover(.init(kind: "anime", query: "群岛"))
    }
    fixture.disconnectNext = "save"
    await #expect(throws: URLError.self) { try await fixture.service.send("save") }
    #expect(fixture.requests("discover").count == 1)
    #expect(fixture.requests("save").count == 1)
  }

  @Test @MainActor func subscriptionCalendarCancellationStopsRetry() async throws {
    let fixture = SubscriptionFixture()
    fixture.disconnectNext = "discover"
    let task = Task { try await fixture.service.discover(.init(kind: "anime", query: "")) }
    for _ in 0..<100 {
      if !fixture.requests("discover").isEmpty { break }
      try await Task.sleep(for: .milliseconds(10))
    }
    task.cancel()
    await #expect(throws: CancellationError.self) { try await task.value }
    #expect(fixture.requests("discover").count == 1)
  }

  @Test @MainActor func subscriptionScheduleFitsBothToolbarWidths() async throws {
    let schedule = AirSchedule(now: Date(timeIntervalSince1970: 1_798_214_400))
    let listings = AirListings(
      (1...20).map { index in
        SubscriptionShow(title: "海岸线", bgm: index, day: index % 7 + 1, total: 12)
      })
    func picker(_ width: CGFloat, wall: Bool = false) -> some View {
      AirPicker(
        schedule: schedule, listings: listings, season: .constant(0), wall: .constant(wall),
        selected: .constant(0)
      ).frame(width: width).fixedSize(horizontal: false, vertical: true)
    }
    let compact = NSHostingView(rootView: picker(320)).fittingSize
    let regular = NSHostingView(rootView: picker(700)).fittingSize
    let wall = NSHostingView(rootView: picker(320, wall: true)).fittingSize
    #expect(compact.width == 320 && regular.width == 700)
    #expect(compact.height > regular.height)
    #expect(compact.height > wall.height)
    if let snapshot = ProcessInfo.processInfo.environment["MYMEDIA_SUBSCRIPTION_PROOF"] {
      try await render(
        VStack(spacing: 30) {
          picker(700)
          picker(320)
        }.padding(24).background(.background), snapshot: snapshot)
    }
  }
#endif

@Test func subscriptionFractionRequiresKnownTotals() {
  #expect(subscriptionFraction("1 / 4") == 0.25)
  #expect(subscriptionFraction("0/12") == 0)
  #expect(subscriptionFraction("12 / 25 集") == 0.48)
  for value in ["等待入库", "2/0", "13/12", "1/2/3", "-1/3"] {
    #expect(subscriptionFraction(value) == nil)
  }
}

@Test func subscriptionBoardShowsMissingEpisodesAndActiveTransfer() throws {
  let json = """
    {"items":[{"id":"show","title":"Test","kind":"anime","typeName":"番剧",
      "status":"待补齐","progress":"11 / 12 集","hint":"缺少第 12 集","updated":0,
      "preparation":{"episode":12,"subtitles":"查找中"}}],
     "shows":{},"kinds":["anime"],"preview":false,"live":true,
     "jobs":{"a":{"key":"show","title":"Test","state":"下载中","progress":0.5,"speed":123,"tag":"a","at":5},
             "b":{"key":"show","title":"Test","state":"完成","progress":1,"tag":"b","at":6}}}
    """
  let data = try JSONDecoder().decode(SubscriptionSnapshot.self, from: Data(json.utf8))
  let item = try #require(data.items.first)
  #expect(item.progressLabel == "已入库 11 / 12 集 · 缺第 12 集")
  #expect(item.subtitleLabel == "字幕 · 第 12 集 · 查找中")
  #expect(SubscriptionLibrary(data).transfers["show"]?.speed == 123)
  let payload = try JSONEncoder().encode(SubscriptionRequest(all: true))
  #expect(try JSONDecoder().decode([String: Bool].self, from: payload) == ["all": true])
}

@Test func subscriptionTransferSeparatesDownloadFromImport() {
  func job(_ state: String, _ progress: Double) -> SubscriptionJob {
    SubscriptionJob(
      title: "Test", state: state, progress: progress, tag: "test", error: nil,
      timestamp: 1, key: "test", speed: 1_048_576)
  }
  let partial = job("downloading", 0.99999)
  #expect(partial.progressText == "99.9% · 1.00 MiB/s")
  #expect(partial.displayStatus("下载中") == "下载中")
  let finished = job("stoppedUP", 1)
  #expect(finished.progressText == "100.0%")
  #expect(finished.displayStatus("下载中") == "等待入库")
  #expect(finished.displayStatus("异常") == "异常")
  #expect(job("checkingUP", 1).displayStatus("下载中") == "校验中")
  #expect(job("downloading", 1).displayStatus("下载中") == "确认中")
}
