import Foundation
import Testing

@testable import MyMediaKit

/// Opt in only with the isolated gateway and synthetic catalogue. Never write
/// to a live service, a remote server, or a preview that already contains data.
private func emptySubscriptionGateway() async throws -> SubscriptionService {
  let address = try #require(ProcessInfo.processInfo.environment["MYMEDIA_SUBSCRIPTION_TEST_URL"])
  let url = try #require(URLComponents(string: address))
  try #require(url.scheme == "http" && url.host == "127.0.0.1" && url.port != nil)
  try #require(url.user == nil && url.password == nil && url.query == nil && url.fragment == nil)
  let service = SubscriptionService(address: address)
  let state = try await service.state()
  try #require(state.preview && !state.live)
  try #require(state.shows.isEmpty && state.items.isEmpty && state.jobs.isEmpty)
  try #require(Set(["anime", "av", "movie", "series"]).isSubset(of: state.kinds))
  return service
}

private func gatewayCandidates(_ service: SubscriptionService) async throws -> [SubscriptionShow] {
  let anime = try await service.discover(.init(kind: "anime", query: "星河测试"))
  let entry = try #require(anime.shows.first)
  try #require(entry.bgm == 456 && entry.title == "星河测试")
  func candidate(
    _ kind: SubscriptionKind, _ text: String, season: String = "1", reference: String
  ) async throws -> SubscriptionShow {
    let query = try #require(MediaSubscriptionQuery(kind: kind, text: text, season: season))
    let results = try await service.find(query.request)
    let matches = query.candidates(results)
    try #require(matches.count == 1)
    let show = try #require(matches.first?.show)
    try #require(show.ref == reference && show.title == text)
    #expect(show.bgm == 0)
    #expect(show.source?.isEmpty == false)
    return show
  }
  return [
    entry,
    try await candidate(.movie, "海岸测试", reference: "wikidata:Q123"),
    try await candidate(.series, "海岸测试", reference: "tvmaze:456"),
    try await candidate(.series, "海岸测试", season: "2", reference: "tvmaze:456"),
    try await candidate(.avCode, "TEST-123", reference: "av:TEST-123"),
  ]
}

private func verifyGatewayUpdates(_ service: SubscriptionService, keys: [String]) async throws {
  let snapshot = try await service.state()
  #expect(snapshot.items.count == keys.count)
  #expect(snapshot.items.contains { $0.privateItem && $0.thumbnail == nil })
  let selected = Array(keys.suffix(2))
  for enabled in [false, true] {
    _ = try await service.send("toggle", .init(keys: selected, enabled: enabled))
    let saved = try await service.state()
    for key in keys {
      #expect(saved.shows[key]?.enabled == (selected.contains(key) ? enabled : true))
    }
  }
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_SUBSCRIPTION_TEST_URL"] != nil))
func subscriptionGatewayRoundTripOnEmptyLocalPreview() async throws {
  let service = try await emptySubscriptionGateway()
  let candidates = try await gatewayCandidates(service)
  var keys = [String]()
  do {
    for show in candidates {
      let kind = try #require(show.kind.flatMap(SubscriptionKind.init))
      _ = try await service.send("save", .init(show: show))
      let library = try await service.library()
      let key = try #require(library.key(for: show, kind: kind))
      keys.append(key)
      #expect(library.data.shows.count == keys.count)
    }
    try #require(Set(keys).count == candidates.count)
    try await verifyGatewayUpdates(service, keys: keys)
  } catch {
    for key in keys { _ = try? await service.send("delete", .init(key: key)) }
    throw error
  }
  for key in keys { _ = try await service.send("delete", .init(key: key)) }
  let final = try await service.state()
  #expect(final.items.isEmpty && final.shows.isEmpty && final.jobs.isEmpty)
  try await gatewayPeople(service)
}

/// The fixture introduces one new credit only after each follow. Existing
/// credits should never become subscriptions without an explicit save.
private func gatewayPeople(_ service: SubscriptionService) async throws {
  let state = try await service.state()
  try #require(state.people?.isEmpty == true && state.shows.isEmpty)
  let choices: [(SubscriptionKind, PersonRole)] = [
    (.movie, .director), (.movie, .actor), (.series, .actor), (.avCode, .actress),
  ]
  for (kind, role) in choices {
    let reference =
      kind == .avCode ? "javdb:star2" : kind == .series ? "tvmaze:701" : "wikidata:Q701"
    let newWork = kind == .avCode ? "av:DEMO-102" : kind == .series ? "tvmaze:801" : "wikidata:Q802"
    let scope = try #require(PersonScope(kind: kind, role: role))
    let request = try #require(scope.search("同名测试"))
    let people = try JSONDecoder().decode(
      [SubscriptionPerson].self, from: await service.send("people", request))
    let person = try #require(people.first { $0.ref == reference })
    let shows = try JSONDecoder().decode(
      [SubscriptionShow].self, from: await service.send("people", scope.works(person)))
    try #require(scope.candidates(shows).count == 1)
    _ = try await service.send("people", scope.follow(person))
    let saved = try await service.state()
    try #require(saved.shows.isEmpty)
    let rule = try #require(scope.rule(for: person, in: saved))
    for enabled in [false, true] {
      _ = try await service.send(
        "people", .init(key: rule.key, enabled: enabled, operation: "toggle"))
      let updated = try await service.state()
      #expect(updated.people?.first?.enabled == enabled)
    }
    _ = try await service.send("people", .init(key: rule.key, operation: "refresh"))
    let checked = try await service.state()
    #expect(checked.people?.first?.added == 1)
    _ = try await service.send("people", .init(key: rule.key, operation: "unfollow"))
    let final = try await service.state()
    try #require(final.people?.isEmpty == true && final.shows.count == 1)
    let (key, show) = try #require(final.shows.first)
    try #require(show.ref == newWork && show.kind == kind.rawValue)
    #expect(show.season == (kind == .series ? 2 : 1))
    _ = try await service.send("delete", .init(key: key))
  }
}
