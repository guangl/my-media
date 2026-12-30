#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Suite(.serialized, ExclusiveAppKitInput()) @MainActor struct SubscriptionInteractionTests {
    @Test func seriesUsesTheConfirmedSeasonListInOneRequest() async throws {
      let fixture = SubscriptionFixture()
      let service = fixture.service
      let show = SubscriptionShow(
        kind: "series", title: "海岸", bgm: 0, day: 0, total: 0, ref: "tvmaze:42", season: 1)
      let seasons = try await service.seasons(for: show)
      #expect(seasons == [1, 3])
      #expect(fixture.requests("seasons").first?["ref"] as? String == show.ref)
      _ = try await service.send("saveSeasons", .init(show: show, seasons: seasons))
      #expect(fixture.requests("saveSeasons").first?["seasons"] as? [Int] == [1, 3])
      #expect(fixture.saved["season-1"]?["season"] as? Int == 1)
      #expect(fixture.saved["season-3"]?["season"] as? Int == 3)
      #expect(fixture.requests("save").isEmpty)
    }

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

    @Test func subscriptionBatchResumesSelectedWorks() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(SubscriptionsView(service: fixture.service))
      defer { screen.close() }
      try await screen.wait("subscription board") { screen.rows == 4 }
      try screen.press(row: 0, fromEnd: 165)
      try await screen.wait("batch controls") { screen.rows == 5 }
      try screen.press(row: 4, fromStart: 100)
      try await Task.sleep(for: .milliseconds(120))
      try screen.press(row: 3, fromEnd: 44)
      try await screen.wait("resume selected") {
        fixture.saved["current"]?["enabled"] as? Bool == true && screen.rows == 4
      }
      #expect(fixture.requests("toggle").count == 1)
    }

    @Test func subscriptionBoardAdaptsToWidthAndLargerText() {
      #expect(subscriptionColumns(390, large: false) == 1)
      #expect(subscriptionColumns(780, large: false) == 2)
      #expect(subscriptionColumns(1296, large: false) == 3)
      #expect(subscriptionColumns(1296, large: true) == 1)
    }

    @Test func subscriptionListFiltersLocallyAndPreservesProviderHints() async throws {
      let fixture = SubscriptionFixture()
      fixture.saved["private"] = [
        "kind": "av", "title": "TEST-123", "ref": "av:TEST-123", "enabled": true,
        "bgm": 0, "day": 0, "total": 1, "season": 1,
      ]
      for index in 1...5 {
        var show = try #require(fixture.saved["current"])
        show["title"] = "海岸线" + String(index)
        show["bgm"] = index
        fixture.saved[String(index)] = show
      }
      let screen = SubscriptionWindow(SubscriptionsView(service: fixture.service))
      defer { screen.close() }
      try await screen.wait("four card rows") { screen.fields.count == 1 && screen.rows == 7 }
      try screen.fill("test-123")
      try await screen.wait("single card row") { screen.rows == 4 }
      try screen.fill("")
      try await screen.wait("reset filter") { screen.rows == 7 }
      #expect(fixture.requests("discover").isEmpty)
      #expect(fixture.requests("state").count == 1)
      let library = try await fixture.service.library()
      #expect(library.hint(for: "private") == "已播 4 集，待补第 2、4 集")
      #expect(library.hint(for: "missing") == nil)
    }

    @Test func subscriptionMoviePosterOpensDetailsWithoutSaving() async throws {
      for enabled in [true, false] {
        let fixture = SubscriptionFixture()
        fixture.canPrepare = enabled
        let screen = SubscriptionWindow(
          SubscriptionContent(service: fixture.service, page: .search(.movie)), width: 390)
        defer { screen.close() }
        try await screen.wait("movie field") { screen.fields.count == 1 }
        let initial = screen.rows
        try screen.fill("灯塔")
        try await screen.search()
        try await screen.wait("movie result") { screen.rows == initial + 2 }
        #expect(fixture.requests("details").isEmpty)
        try screen.press(row: screen.rows - 1, fromStart: 50)
        try await screen.wait("details sheet") {
          screen.window.attachedSheet != nil && (!enabled || !fixture.requests("details").isEmpty)
        }
        if enabled {
          let request = try #require(fixture.requests("details").first)
          #expect(request["ref"] as? String == "movie:123")
          #expect(request["kind"] as? String == "movie")
          #expect(request["q"] == nil && request["show"] == nil)
        }
        try clickBackground(screen.window)
        try await screen.wait("close preview") { screen.window.attachedSheet == nil }
        #expect(fixture.requests("details").count == (enabled ? 1 : 0))
        #expect(fixture.requests("save").isEmpty)
        #expect(fixture.requests("refresh").isEmpty)
      }
    }

    @Test func subscriptionMovieResourceRetryOnlyRefreshesThisWork() async throws {
      let fixture = SubscriptionFixture()
      let show = SubscriptionShow(
        kind: "movie", title: "灯塔", bgm: 0, day: 0, total: 1,
        enabled: true, ref: "wikidata:Q123")
      let work = SubscriptionSnapshot.Item(
        id: "film", title: "灯塔", image: nil, kind: "movie", typeName: "电影",
        status: "异常", progress: "", hint: "Torrents.csv 索引请求超时", updated: 0, preparation: nil)
      var editor = SubscriptionEditor(
        service: fixture.service, key: work.id, show: show,
        work: work, saved: {})
      #expect(!editor.canRetry)
      editor.live = true
      #expect(editor.canRetry)
      let screen = SubscriptionWindow(
        editor.frame(maxHeight: .infinity, alignment: .bottom), width: 448)
      defer { screen.close() }
      try await screen.wait("movie editor") { screen.window.contentView != nil }
      try screen.click(CGPoint(x: 224, y: 87))
      try await screen.wait("single refresh") { fixture.requests("refresh").count == 1 }
      #expect(fixture.requests("refresh").first as? [String: String] == ["key": "film"])
      #expect(fixture.requests("details").isEmpty)
      #expect(fixture.requests("toggle").isEmpty)
    }

    @Test func subscriptionPreviewDecodesDetailsAndHandlesEmptyResults() async throws {
      let fixture = SubscriptionFixture()
      let show = SubscriptionShow(
        kind: "series", title: "灯塔", bgm: 0, day: 0, total: 8,
        ref: "tmdb:123", season: 2)
      let details = try await fixture.service.details(for: show)
      #expect(details?.summary == "海岸往事")
      #expect(details?.date == "2026-01-22")
      #expect(fixture.requests("details").first?["season"] as? Int == 2)
      fixture.details = [:]
      let empty = try await fixture.service.details(for: show)
      #expect(empty == nil)
    }

    @Test func seriesSearchAcceptsNewInputAfterNoMatches() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .search(.series)))
      defer { screen.close() }
      try await screen.wait("series fields") { screen.fields.count == 2 }
      let table = try #require(screen.controls(NSTableView.self).first)
      let query = try #require(screen.fields.first)
      #expect(screen.fields.allSatisfy { !$0.isDescendant(of: table) })
      try screen.fill("空结果")
      try await screen.search()
      try await screen.wait("no matches") { screen.rows == 1 }
      let frame = query.convert(query.bounds, to: nil)
      try screen.click(CGPoint(x: frame.maxX + 20, y: frame.midY))
      try await screen.wait("clear query") { query.stringValue.isEmpty && screen.rows == 0 }
      #expect(screen.fields.first === query)
      try screen.fill("99.9% 刑辩律师")
      try screen.fill("2", field: 1)
      try await screen.search()
      try await screen.wait("second result") { screen.rows == 2 }
      #expect(fixture.requests("discover").count == 2)
      #expect(fixture.requests("discover").last?["q"] as? String == "99.9% 刑辩律师")
      #expect(fixture.requests("discover").last?["season"] as? Int == 2)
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
    @Test func subscriptionCalendarReloadsInPlaceAfterServiceError() async throws {
      let fixture = SubscriptionFixture()
      fixture.failNext = "discover"
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .search(.anime)))
      defer { screen.close() }
      try await screen.wait("calendar error") {
        fixture.requests("discover").count == 1 && screen.rows == 4
      }
      try screen.press(row: 3, fromEnd: 62)
      try await screen.wait("reloaded calendar") {
        fixture.requests("discover").count == 2 && screen.rows == 5
      }
      #expect(fixture.requests("save").isEmpty)
    }

    @Test func subscriptionCalendarSaveKeepsOtherPostersAndScrollPositionStable() async throws {
      let fixture = SubscriptionFixture()
      fixture.calendarCount = 10
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .search(.anime))
          .preferredColorScheme(.dark), width: 1040)
      defer { screen.close() }
      try await screen.wait("two poster rows") { screen.rows == 6 }
      let table = try #require(screen.controls(NSTableView.self).first)
      table.scrollRowToVisible(5)
      try await screen.wait("last poster row") { table.visibleRect.contains(table.rect(ofRow: 5)) }
      let view = try #require(screen.window.contentView)
      let row = table.convert(table.rect(ofRow: 5), to: view)
      // Sample inside the first cover while subscribing to the middle one.
      func firstCover() throws -> NSColor {
        let area = CGRect(x: row.minX + 80, y: row.midY, width: 4, height: 4)
        let image = try #require(view.bitmapImageRepForCachingDisplay(in: area))
        view.cacheDisplay(in: area, to: image)
        return try #require(image.colorAt(x: 1, y: 1))
      }
      let color = try firstCover()
      fixture.stateDelay = .milliseconds(800)
      try screen.press(row: 5, fromStart: 510)
      try await screen.wait("subscription refresh") { fixture.requests("state").count == 2 }
      #expect(table.convert(table.rect(ofRow: 5), to: view) == row)
      #expect(try firstCover() == color)
      try screen.press(row: 5, fromStart: 510)
      try await Task.sleep(for: .seconds(1))
      #expect(table.convert(table.rect(ofRow: 5), to: view) == row)
      #expect(try firstCover() == color)
      #expect(fixture.requests("save").count == 1)
      #expect(fixture.requests("discover").count == 1)
    }

    @Test func subscriptionCalendarScrollKeepsRowsAndDoesNotRepeatDiscovery() async throws {
      let fixture = SubscriptionFixture()
      fixture.calendarCount = 82
      let screen = SubscriptionWindow(
        SubscriptionContent(service: fixture.service, page: .search(.anime)), width: 1040)
      defer { screen.close() }
      // Paused notice, query, picker, heading, then 17 rows of five posters.
      try await screen.wait("poster rows") { screen.rows == 21 }
      let table = try #require(screen.controls(NSTableView.self).first)
      for row in [20, 10, 0, 20, 0] {
        table.scrollRowToVisible(row)
        try await screen.wait("visible row") {
          table.rows(in: table.visibleRect).contains(row) && screen.rows == 21
        }
      }
      #expect(fixture.requests("discover").count == 1)
    }

    @Test func subscriptionAnimeCalendarSearchOpensEditorWithoutDeleting() async throws {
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
      try await screen.wait("anime editor") { screen.window.attachedSheet != nil }
      try clickBackground(screen.window)
      try await screen.wait("editor closed") { screen.window.attachedSheet == nil }
      #expect(fixture.requests("delete").isEmpty)
      #expect(fixture.saved["current"] != nil)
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
