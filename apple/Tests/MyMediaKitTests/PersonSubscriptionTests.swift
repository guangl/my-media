import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import Observation
  import SwiftUI
#endif

private func personSnapshot(privateEnabled: Bool = false) throws -> SubscriptionSnapshot {
  let kinds = privateEnabled ? #"["movie","series","av"]"# : #"["movie","series"]"#
  let state = """
    {"items":[],"shows":{},"jobs":{},"kinds":\(kinds),"preview":true,"live":false,"people":[
    {"key":"d","kind":"movie","role":"director","ref":"tmdb:7","name":"林泽",
     "enabled":true,"at":1700000000,"added":2,"error":""},
    {"key":"a","kind":"series","role":"actor","ref":"tmdb:7","name":"林泽",
     "enabled":false,"at":0,"added":0,"error":"暂时无法访问来源"},
    {"key":"p","kind":"av","role":"actress","ref":"javdb:star","name":"星岛",
     "enabled":true,"at":0,"added":1,"error":""},
    {"key":"x","kind":"series","role":"unknown","ref":"tmdb:7","name":"林泽",
     "enabled":true,"at":0,"added":0,"error":""}]}
    """
  return try JSONDecoder().decode(SubscriptionSnapshot.self, from: Data(state.utf8))
}

@Test func subscriptionPersonCreditsSeparateRolesAndHideUnsupportedKinds() throws {
  #expect(PersonRole.choices(for: .movie).map(\.label) == ["导演", "演员"])
  #expect(PersonRole.choices(for: .series) == [.actor])
  #expect(PersonRole.choices(for: .avCode).map(\.label) == ["女优"])
  #expect(PersonRole.choices(for: .anime).isEmpty)
  #expect(PersonScope(kind: .series, role: .director) == nil)
  #expect(PersonScope(kind: .avCode, role: .actor) == nil)
  let snapshot = try personSnapshot()
  #expect(snapshot.visiblePeople.map(\.id) == ["d", "a"])
  #expect(try personSnapshot(privateEnabled: true).visiblePeople.map(\.id) == ["d", "a", "p"])
  let person = SubscriptionPerson(ref: "tmdb:7", name: "林泽", hint: "")
  #expect(person.sourceLabel == "TMDB #7")
  #expect(PersonScope(kind: .movie, role: .director)?.rule(for: person, in: snapshot)?.key == "d")
  #expect(PersonScope(kind: .movie, role: .actor)?.rule(for: person, in: snapshot) == nil)
  #expect(PersonScope(kind: .series, role: .actor)?.rule(for: person, in: snapshot)?.key == "a")
}

@Test func subscriptionPersonRequestsKeepPrivateQueriesOutOfURLs() throws {
  let scope = try #require(PersonScope(kind: .avCode, role: .actress))
  let service = SubscriptionService(address: "https://subscriptions.invalid/local")
  let person = SubscriptionPerson(ref: "javdb:star", name: "星岛", hint: "")
  #expect(person.sourceLabel == "JavDB #star")
  #expect(scope.search("  \n") == nil)
  func payload(_ body: SubscriptionRequest) throws -> [String: String] {
    let request = try service.makeRequest("people", body)
    #expect(
      request.url?.absoluteString == "https://subscriptions.invalid/local/api/subscriptions/people")
    #expect(request.httpMethod == "POST")
    #expect(request.value(forHTTPHeaderField: "Cache-Control") == "no-store")
    let data = try #require(request.httpBody)
    return try JSONDecoder().decode([String: String].self, from: data)
  }
  let search = try #require(scope.search("  星岛 "))
  #expect(try payload(search) == ["op": "search", "q": "星岛", "kind": "av", "role": "actress"])
  #expect(scope.works(person).includeFC2 == nil)
  #expect(scope.works(person, includeFC2: true).includeFC2 == true)
  #expect(scope.follow(person, includeFC2: true).includeFC2 == true)
  let works = try payload(scope.works(person))
  #expect(works == ["op": "works", "ref": "javdb:star", "kind": "av", "role": "actress"])
  let follow = try payload(scope.follow(person))
  #expect(follow == works.merging(["op": "follow", "name": "星岛"]) { _, new in new })
}

#if os(macOS)
  @MainActor @Observable private final class BrowserNavigation {
    var path: [SubscriptionPage] = []
  }

  @MainActor private final class PeopleFixture {
    var calls = [[String: Any]]()
    var operations: [String] { calls.compactMap { $0["op"] as? String } }
    lazy var service = SubscriptionService(
      address: "https://subscriptions.invalid",
      transport: SubscriptionTransport { [weak self] request in
        guard let self else { throw CancellationError() }
        return try await self.reply(request)
      })

    func reply(_ request: URLRequest) throws -> (Data, URLResponse) {
      let body = try #require(request.httpBody)
      let object = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
      calls.append(object)
      let result: String
      switch object["op"] as? String {
      case "search":
        result = """
          [{"name":"陈川","hint":"《群岛》","ref":"tmdb:8"},
           {"name":"陈川","hint":"《北岸》","ref":"tmdb:9"},
           {"name":"重复","hint":"","ref":"tmdb:9"}]
          """
      case "works":
        result = """
          [{"title":"北岸","kind":"series","ref":"tmdb:8","season":1,"bgm":0,"day":0,"total":6},
           {"title":"北岸","kind":"series","ref":"tmdb:8","season":2,"bgm":0,"day":0,"total":8},
           {"title":"重复","kind":"series","ref":"tmdb:8","season":2,"bgm":0,"day":0,"total":8},
           {"title":"电影","kind":"movie","ref":"tmdb:8","bgm":0,"day":0,"total":1},
           {"title":"缺季号","kind":"series","ref":"tmdb:8","bgm":0,"day":0,"total":1}]
          """
      default: result = #"{"ok":true}"#
      }
      let url = try #require(request.url)
      let response = try #require(
        HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil))
      return (Data(result.utf8), response)
    }
  }

  @Test @MainActor func subscriptionPersonLookupKeepsSeasonsAndRejectsLateResponses() async throws {
    let scope = try #require(PersonScope(kind: .series, role: .actor))
    let fixture = PeopleFixture()
    let lookup = PersonLookup()
    lookup.search("旧姓名", scope: scope, service: fixture.service)
    let pending = try #require(lookup.pending)
    lookup.reset()
    lookup.search("陈川", scope: scope, service: fixture.service)
    lookup.search("重复", scope: scope, service: fixture.service)
    await pending.value
    await lookup.pending?.value
    #expect(fixture.operations == ["search"])
    #expect(lookup.matches.map(\.id) == ["tmdb:8", "tmdb:9"])
    let person = try #require(lookup.matches.last)
    lookup.select(person, scope: scope, service: fixture.service)
    await lookup.pending?.value
    #expect(lookup.selected?.id == "tmdb:9")
    #expect(lookup.works.map(\.show.season) == [1, 2])
    #expect(fixture.operations == ["search", "works"])
    lookup.back()
    #expect(lookup.works.isEmpty && lookup.selected == nil && lookup.matches.count == 2)
  }

  @MainActor private func capturePersonWorks(_ screen: SubscriptionWindow) throws {
    if let dest = ProcessInfo.processInfo.environment["MYMEDIA_PEOPLE_SUBSCRIPTION_PROOF"] {
      let view = try #require(screen.window.contentView)
      let bitmap = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
      view.cacheDisplay(in: view.bounds, to: bitmap)
      let data = try #require(bitmap.representation(using: .png, properties: [:]))
      try data.write(to: URL(fileURLWithPath: dest))
    }
  }

  @Test @MainActor func subscriptionPersonSearchFollowsSelectedCreditsAndSavesAnExistingSeason()
    async throws
  {
    @Bindable var navigation = BrowserNavigation()
    let fixture = PeopleFixture()
    let library = try SubscriptionLibrary(personSnapshot())
    var refreshed = 0
    let screen = SubscriptionWindow(
      NavigationStack(path: $navigation.path) {
        VideoSubscriptionBrowser(
          kind: .series, library: library, service: fixture.service, refresh: { refreshed += 1 },
          manage: { _ in Issue.record("Expected a new work") },
          openPerson: { navigation.path.append(.person($0, $1)) }
        )
        .navigationDestination(for: SubscriptionPage.self) { page in
          if case .person(let scope, let person) = page {
            List {
              PersonWorks(
                scope: scope, person: person, library: library, service: fixture.service,
                refresh: { refreshed += 1 }, manage: { _ in Issue.record("Expected a new work") })
            }.subscriptionList()
          }
        }
      }, width: 360)
    defer { screen.close() }
    try await screen.wait("search by series or actor") { screen.fields.count == 2 }
    // The fixture's preview notice occupies row zero. The second choice is the actor search.
    try screen.press(row: 1, fromEnd: 72)
    try await screen.wait("open name input") { screen.fields.count == 1 }
    let count = screen.rows
    try screen.fill(" 陈川 ")
    #expect(fixture.calls.isEmpty)
    try await screen.search()
    try await screen.wait("namesakes") { screen.rows >= count + 2 }
    try screen.press(row: screen.rows - 1, fromStart: 60)
    try await screen.wait("seasons") { screen.fields.isEmpty && screen.rows == 5 }
    #expect(fixture.operations == ["search", "works"])
    try screen.press(row: screen.rows - 1)
    try await screen.wait("save second season") { refreshed == 1 }
    let show = try #require(fixture.calls.last?["show"] as? [String: Any])
    #expect(show["season"] as? Int == 2)
    try capturePersonWorks(screen)
    try screen.press(row: 0, fromStart: 82, fromBottom: 54)
    try await screen.wait("subscribe to new works") { refreshed == 2 }
    #expect(fixture.operations == ["search", "works", "follow"])
    #expect(fixture.calls.last?["ref"] as? String == "tmdb:9")
    #expect(fixture.calls.last?["role"] as? String == "actor")
    navigation.path.removeLast()
    try await screen.wait("return without repeating a search") { screen.fields.count == 1 }
    #expect(screen.fields.first?.stringValue == " 陈川 ")
    #expect(fixture.calls.count == 4)
  }

  @Test @MainActor func subscriptionPersonModesRequireExplicitSubmission() async throws {
    let snapshot = try personSnapshot(privateEnabled: true)
    let library = SubscriptionLibrary(snapshot)
    let fixture = PeopleFixture()
    let service = fixture.service
    for kind in [SubscriptionKind.movie, .series, .avCode] {
      let browser = VideoSubscriptionBrowser(
        kind: kind, library: library, service: service, refresh: {}, manage: { _ in },
        openPerson: { _, _ in })
      let screen = SubscriptionWindow(NavigationStack { browser }, width: 320)
      defer { screen.close() }
      try await screen.wait("media tabs") { screen.fields.count == (kind == .series ? 2 : 1) }
      #expect(
        browser.searchOptions.map(\.0) == [nil] + PersonRole.choices(for: kind).map(Optional.some))
      try screen.press(row: 1, fromEnd: 64)
      let role = try #require(PersonRole.choices(for: kind).last)
      try await screen.wait("person search") {
        screen.fields.count == 1
          && screen.fields.first?.placeholderString == "搜索" + role.label + "姓名"
      }
      let count = fixture.calls.count
      try screen.fill("同名人物")
      try await screen.wait("local draft") { screen.fields.first?.stringValue == "同名人物" }
      #expect(fixture.calls.count == count)
      try await screen.search()
      try await screen.wait("name submitted") { fixture.calls.count == count + 1 }
      #expect(fixture.calls.last?["kind"] as? String == kind.rawValue)
      #expect(fixture.calls.last?["role"] as? String == role.rawValue)
    }
    let extra = PersonRule(
      key: "e", kind: "movie", role: "actor", ref: "tmdb:5", name: "许川",
      enabled: true, checkedAt: 0, added: 1, error: "")
    let rules = SubscriptionWindow(
      List {
        PersonRuleList(rules: snapshot.visiblePeople + [extra], service: service, refresh: {})
      }, width: 320)
    defer { rules.close() }
    try await rules.wait("first three people") { rules.rows == 5 }
    try rules.press(row: 4, fromStart: 50)
    try await rules.wait("all people") { rules.rows == 6 }
    try rules.press(row: 5, fromStart: 40)
    try await rules.wait("collapse list") { rules.rows == 5 }
    #expect(fixture.operations == ["search", "search", "search"])
  }
#endif

@Test @MainActor func subscriptionPerformerCreditsRequireVerifiedSolo() async throws {
  let scope = try #require(PersonScope(kind: .avCode, role: .actress))
  let person = SubscriptionPerson(ref: "javdb:demo", name: "星岛", hint: "")
  let service = SubscriptionService(
    address: "https://subscriptions.invalid",
    transport: SubscriptionTransport { request in
      let url = try #require(request.url)
      let response = try #require(
        HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil))
      let body = String(data: request.httpBody ?? Data(), encoding: .utf8) ?? ""
      let result: String
      if url.lastPathComponent == "people" {
        result = """
          [{"title":"ABC-123","kind":"av","ref":"av:ABC-123","bgm":0,"day":0,"total":1},
           {"title":"ABC-124","kind":"av","ref":"av:ABC-124","bgm":0,"day":0,"total":1},
           {"title":"ABC-125","kind":"av","ref":"av:ABC-125","bgm":0,"day":0,"total":1},
           {"title":"FC2-PPV-1234567","kind":"av","ref":"av:FC2-PPV-1234567","bgm":0,"day":0,"total":1}]
          """
      } else if body.contains("ABC-123") {
        result = """
          {"title":"测试片名","performerCount":1,"solo":true,
           "date":"2099-01-01","upcoming":true}
          """
      } else if body.contains("ABC-124") {
        result = #"{"performerCount":14,"solo":false,"poster":"https://invalid.test/unsafe.jpg"}"#
      } else {
        result = "null"
      }
      return (Data(result.utf8), response)
    })
  let lookup = PersonLookup()
  lookup.select(person, scope: scope, service: service, prepare: true)
  await lookup.pending?.value
  #expect(lookup.visibleWorks(includeAll: false).map(\.show.title) == ["ABC-123"])
  #expect(lookup.visibleWorks(includeAll: true).count == 3)
  #expect(lookup.credits[lookup.works[0].id]?.label == "待发行 · 2099-01-01 · 1 人出演")
  #expect(lookup.credits[lookup.works[1].id]?.cover(at: service.address) == nil)
  #expect(lookup.works.count == 3)
  lookup.select(person, scope: scope, service: service, prepare: true, includeFC2: true)
  await lookup.pending?.value
  #expect(lookup.visibleWorks(includeAll: true, includeFC2: true).count == 4)
  #expect(lookup.visibleWorks(includeAll: true).count == 3)
  #expect(lookup.visibleWorks(includeAll: false, includeFC2: true).count == 1)
}
