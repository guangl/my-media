import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

@MainActor
struct ContinuingShelfTests {
  private let server = "file:///continuing-" + UUID().uuidString

  private func movie(_ name: String, remaining: Double) -> Clip {
    Clip.with {
      $0.id = name
      $0.libraryID = "films"
      $0.title = name
      $0.playable = true
      $0.progress.position = 120
      $0.progress.duration = 120 + remaining
    }
  }

  @Test func estimatesUseTheSameLeadInAndRateAsPlayback() throws {
    let suite = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: suite))
    defer { storage.removePersistentDomain(forName: suite) }
    storage.set(1.5, forKey: "defaultRate")
    let clip = movie("潮汐", remaining: 1795)
    TrackPreferences(clip, server: server, defaults: storage).rememberRate(2)
    let time = try #require(WatchTime(clip, server: server, back: 5, defaults: storage))
    #expect(time.seconds == 900)
    #expect(time.label == "2× · 约 15 分钟")
    let client = PlaybackClient(address: server)
    #expect(
      HomeTile(item: clip, client: client, resume: true, estimate: time).caption == time.label)
    #expect(HomeTile(item: clip, client: client, resume: true).caption == "剩余 30 分钟")
    let other = WatchTime(clip, server: "other", back: 5, defaults: storage)
    #expect(other?.seconds == 1200)
    var measured = clip
    measured.progress.duration = 0
    measured.progress.position = 3
    measured.measuredSeconds = 121
    let brief = WatchTime(measured, server: server, back: 10, defaults: storage)
    #expect(brief?.seconds == 60.5 && brief?.label == "2× · 约 2 分钟")
    measured.playable = false
    #expect(WatchTime(measured, server: server, back: 0, defaults: storage) == nil)
  }

  @Test func timeLimitsUseExactSecondsAndKeepUnknownLengthsLast() throws {
    let suite = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: suite))
    defer { storage.removePersistentDomain(forName: suite) }
    storage.set(1.0, forKey: "defaultRate")
    let items = [
      movie("未知", remaining: .nan), movie("正好", remaining: 900),
      movie("超时", remaining: 900.1), movie("已到末尾", remaining: 0),
      movie("同样长", remaining: 900), movie("短片", remaining: 5),
    ]
    let times = items.reduce(into: [String: WatchTime]()) { result, clip in
      result[clip.id] = WatchTime(clip, server: server, back: 0, defaults: storage)
    }
    #expect(times.count == 4)
    var filter = ContinuingFilter()
    func names() -> [String] { filter.results(in: items, estimates: times).map(\.title) }
    #expect(names() == items.map(\.title))
    filter.minutes = 15
    #expect(names() == ["正好", "同样长", "短片"])
    filter.order = .shortest
    #expect(names() == ["短片", "正好", "同样长"])
    filter.minutes = nil
    filter.order = .longest
    #expect(names() == ["超时", "正好", "同样长", "短片", "未知", "已到末尾"])
    filter.search = "短"
    #expect(names() == ["短片"])
  }

  @Test func searchesCombineSeriesAndExactEpisodeNumbers() {
    var clip = movie("Northern Lights", remaining: 400)
    clip.series = "北极光"
    clip.season = "2"
    clip.episode = "12"
    clip.fields = [
      .with {
        $0.key = "episodeTitle"
        $0.value = "回家"
      }
    ]
    for query in [
      " lights  回家", "北极光 S02E12", "第１２集", "E012", "第 12 集", "S2 E12",
      "北极光 Ｓ０２ Ｅ１２ 回家", "北极光 第 12 集",
    ] {
      #expect(ContinuingFilter(search: query).results(in: [clip], estimates: [:]) == [clip])
    }
    for query in [
      "s01e12", "S1 E12", "北极光 2", "第1集", "S" + String(repeating: "9", count: 90) + "E12",
    ] {
      #expect(ContinuingFilter(search: query).results(in: [clip], estimates: [:]).isEmpty)
    }
  }

  #if os(macOS)
    @Test func continuingShelfRendersTimeFiltersAndClearableEmptyResults() async throws {
      let client = PlaybackClient(address: server)
      let items = [
        movie("潮汐来信", remaining: 758), movie("穿过群山的列车", remaining: 962),
        movie("春日航线", remaining: 2465), movie("灯塔以南", remaining: 1287),
      ]
      let response = ShelfData.with { $0.continuing = items.map(\.id) }
      let store = ShelfStore(client: client) { _ in response }
      await store.sync(home: true)
      let row = HomeRow(.continuing)
      let clips = Dictionary(uniqueKeysWithValues: items.map { ($0.id, $0) })
      try await render(
        NavigationStack { ExpandedShelf(row: row, store: store, clips: clips) },
        snapshot: ProcessInfo.processInfo.environment["MYMEDIA_CONTINUING_PROOF"])
      for filter in [ContinuingFilter(search: "无匹配"), ContinuingFilter(minutes: 30)] {
        try await render(
          NavigationStack {
            ContinuingShelf(row: row, store: store, items: items, loading: false, filter: filter)
          }.frame(width: 360))
      }
      #expect(store.pending.isEmpty)
    }
  #endif
}
