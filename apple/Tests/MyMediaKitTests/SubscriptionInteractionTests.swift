#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Suite(.serialized) @MainActor struct SubscriptionInteractionTests {
    @Test func subscriptionEditorKeepsCancellationSeparateFromToggle() async throws {
      let fixture = SubscriptionFixture()
      let data = try await fixture.service.library().data
      let show = try #require(data.shows["current"])
      let work = try #require(data.items.first { $0.id == "current" })
      let editor = SubscriptionEditor(
        service: fixture.service, key: work.id, show: show, work: work, saved: {})
      let screen = SubscriptionWindow(
        editor.frame(maxHeight: .infinity, alignment: .bottom), width: 448)
      defer { screen.close() }
      try await screen.wait("editor") { screen.window.contentView != nil }
      let left = CGPoint(x: 120, y: 37)
      let right = CGPoint(x: 328, y: 37)
      try screen.click(left)
      try await Task.sleep(for: .milliseconds(150))
      #expect(fixture.requests("delete").isEmpty)
      try screen.click(left)
      try await Task.sleep(for: .milliseconds(150))
      try screen.click(right)
      try await screen.wait("resume") { fixture.requests("toggle").count == 1 }
      #expect(fixture.saved["current"]?["enabled"] as? Bool == true)
      #expect(fixture.requests("delete").isEmpty)
    }

    @Test func subscriptionListFiltersLocallyAndPreservesProviderHints() async throws {
      let fixture = SubscriptionFixture()
      fixture.saved["private"] = [
        "kind": "av", "title": "TEST-123", "ref": "av:TEST-123", "enabled": true,
        "bgm": 0, "day": 0, "total": 1, "season": 1,
      ]
      let screen = SubscriptionWindow(SubscriptionsView(service: fixture.service))
      defer { screen.close() }
      try await screen.wait("subscription rows") { screen.fields.count == 1 && screen.rows >= 4 }
      let count = screen.rows
      try screen.fill("test-123")
      try await screen.wait("local filtering") { screen.rows == count - 1 }
      try screen.fill("")
      try await screen.wait("reset filter") { screen.rows == count }
      #expect(fixture.requests("discover").isEmpty)
      #expect(fixture.requests("state").count == 1)
      let library = try await fixture.service.library()
      #expect(library.hint(for: "private") == "已播 4 集，待补第 2、4 集")
      #expect(library.hint(for: "missing") == nil)
    }

    @Test func subscriptionSeriesSearchSubmitsTheChosenSeasonAndSavesItsResult() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .search(.series)))
      defer { screen.close() }
      try await screen.wait("series search") { screen.fields.count == 2 }
      #expect(fixture.requests("discover").isEmpty)
      let initialRows = screen.rows
      try screen.fill("  海岸  ")
      try screen.fill("3", field: 1)
      try await screen.search()
      try await screen.wait("series search results") { fixture.requests("discover").count == 1 }
      let request = try #require(fixture.requests("discover").first)
      #expect(request["kind"] as? String == "series")
      #expect(request["q"] as? String == "海岸")
      #expect(request["season"] as? Int == 3)
      try await screen.wait("subscription result row") { screen.rows == initialRows + 2 }
      try screen.press(row: screen.rows - 1)
      try await screen.wait("refresh after save") { fixture.requests("state").count == 2 }
      let saved = try #require(fixture.saved["added"])
      #expect(saved["season"] as? Int == 3)
      #expect(saved["ref"] as? String == "series:123")
      #expect(fixture.requests("save").count == 1)
    }

    @Test func seasonButtonsRespectLimitsAndRejectInvalidTypedValues() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .search(.series)), width: 320)
      defer { screen.close() }
      try await screen.wait("season controls") { screen.fields.count == 2 }
      try screen.fill("海岸")
      func adjust(_ increment: Bool, expected: String) async throws {
        let field = try #require(screen.fields.last)
        let rect = field.convert(field.bounds, to: nil)
        try screen.click(CGPoint(x: increment ? rect.maxX + 35 : rect.minX - 35, y: rect.midY))
        try await screen.wait("season \(expected)") { screen.fields.last?.stringValue == expected }
      }
      try await adjust(false, expected: "1")
      try await adjust(true, expected: "2")
      try screen.fill("999", field: 1)
      try await screen.wait("last season") { screen.fields.last?.stringValue == "999" }
      try await adjust(true, expected: "999")
      try await adjust(false, expected: "998")
      try screen.fill("1000", field: 1)
      try await screen.search()
      #expect(fixture.requests("discover").isEmpty)
      try screen.fill("7", field: 1)
      try await screen.search()
      try await screen.wait("valid season") { fixture.requests("discover").count == 1 }
      #expect(fixture.requests("discover").first?["season"] as? Int == 7)
    }

    @Test func subscriptionCodeLookupRequiresExplicitSubmissionAndRecoversFromFailure() async throws
    {
      let fixture = SubscriptionFixture()
      fixture.failNext = "discover"
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .search(.avCode)), width: 380)
      defer { screen.close() }
      try await screen.wait("private lookup") { screen.fields.count == 1 }
      let count = screen.rows
      try screen.fill("TEST-123")
      #expect(fixture.requests("discover").isEmpty)
      try await screen.search()
      try await screen.wait("lookup error") { screen.rows == count + 1 }
      try await screen.search()
      try await screen.wait("private result") { screen.rows >= count + 2 }
      let requests = fixture.requests("discover")
      try #require(requests.count == 2)
      for body in requests {
        #expect(body as? [String: String] == ["kind": "av", "q": "TEST-123"])
      }
      #expect(fixture.requests("save").isEmpty)
    }
  }
#endif

#if os(macOS)
  extension SubscriptionInteractionTests {
    @Test func subscriptionAnimeCalendarSearchAndUnsubscribeUseTheCorrectServiceKey() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .add))
      defer { screen.close() }
      try await screen.wait("type choices") { screen.rows == 3 }
      try screen.press(row: 1, fromStart: 90)
      try await screen.wait("daily calendar") {
        fixture.requests("discover").count == 1 && screen.fields.count == 1 && screen.rows >= 5
      }
      let calendar = try #require(fixture.requests("discover").first)
      #expect(calendar["kind"] as? String == "anime")
      #expect(calendar["q"] as? String == "")
      #expect(calendar["season"] == nil)
      try screen.fill("  群岛  ")
      try await screen.search()
      try await screen.wait("anime search") { fixture.requests("discover").count == 2 }
      #expect(fixture.requests("discover").last?["q"] as? String == "群岛")
      try await screen.wait("anime rows") { screen.rows == 5 }
      try screen.press(row: 3, fromStart: 110)
      try await screen.wait("anime cancellation") { fixture.requests("state").count == 2 }
      #expect(fixture.requests("delete").first?["key"] as? String == "current")
      #expect(fixture.saved.isEmpty)
    }

    @Test func subscriptionDownloadControlsSendOnlyTheActiveTaskTag() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .downloads))
      defer { screen.close() }
      try await screen.wait("download rows") { screen.rows >= 5 }
      let table = try #require(screen.controls(NSTableView.self).first)
      let active = screen.rows - 2
      let finished = screen.rows - 1
      #expect(table.rect(ofRow: active).height > table.rect(ofRow: finished).height)
      for (index, action) in ["stop", "startTask", "retry"].enumerated() {
        try screen.press(row: active, fromStart: 38 + CGFloat(index) * 62, fromBottom: 22)
        try await screen.wait("task action \(action)") {
          fixture.requests("state").count == index + 2
        }
        try #require(fixture.requests(action).count == 1)
        #expect(fixture.requests(action).first?["tag"] as? String == "one")
      }
    }

    @Test func subscriptionSettingsLoadInTheGroupedFormWithoutEagerSync() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(
        NavigationStack {
          Form { SubscriptionSettings(service: fixture.service) }.formStyle(.grouped)
        })
      defer { screen.close() }
      try await screen.wait("personal feed input") { !screen.fields.isEmpty }
      #expect(fixture.requests("state").count == 1)
      #expect(fixture.requests("anibt").isEmpty)
      #expect(fixture.connected)
    }

    @Test func subscriptionFeedDisconnectClearsTheDraftAndRefreshesStatus() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(List { SubscriptionSettings(service: fixture.service) })
      defer { screen.close() }
      try await screen.wait("personal feed settings") { screen.fields.count == 1 }
      try screen.press(row: screen.rows - 2, fromStart: 38)
      try await screen.wait("manual feed refresh") { fixture.requests("state").count == 2 }
      #expect(fixture.requests("anibt").first?["link"] == nil)
      try screen.fill("https://feed.invalid/private")
      try screen.press(row: screen.rows - 1, fromStart: 30)
      try await screen.wait("disconnected feed") {
        !fixture.connected && screen.fields.first?.stringValue == ""
      }
      #expect(fixture.requests("anibt").last?["disconnect"] as? Bool == true)
      #expect(fixture.requests("anibt").last?["link"] == nil)
    }
  }
#endif
