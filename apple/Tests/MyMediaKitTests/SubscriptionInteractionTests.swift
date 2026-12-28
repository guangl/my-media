#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Suite(.serialized) @MainActor struct SubscriptionInteractionTests {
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
      try await screen.wait("three task controls") { screen.controls(NSButton.self).count == 3 }
      for (index, action) in ["stop", "startTask", "retry"].enumerated() {
        let controls = screen.controls(NSButton.self).sorted {
          $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX
        }
        try #require(controls.count == 3)
        try screen.press(controls[index])
        try await screen.wait("task action \(action)") {
          fixture.requests("state").count == index + 2
        }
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
