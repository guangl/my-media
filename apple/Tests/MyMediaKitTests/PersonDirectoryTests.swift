import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

@Test func personDirectoryRoutesAndIdentities() throws {
  let client = PlaybackClient(address: "http://localhost:8787")
  let name = "张 & 张 / 李"
  let url = try client.directoryURL(name: name)
  #expect(url.path == "/api/people")
  #expect(
    URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems == [
      URLQueryItem(name: "name", value: name)
    ])
  #expect(try client.directoryURL(id: "123").path == "/api/people/123")
  #expect(throws: URLError.self) { try client.directoryURL(id: "../123") }
  #expect(throws: URLError.self) {
    try PlaybackClient(address: "file:///").directoryURL(name: name)
  }
  #expect(client.portraitURL("") == nil)
  #expect(client.portraitURL("//other.test/a") == nil)
  #expect(client.portraitURL("/images/posters/photo.webp")?.path == "/images/posters/photo.webp")
  let candidates = try JSONDecoder().decode(
    [PersonCandidate].self,
    from: Data(
      """
      [{"id":"1","name":"叶青","original":"叶青","knownFor":"山间","photo":""},
      {"id":"2","name":"叶青","original":"Ye Qing","knownFor":"海上","photo":""}]
      """.utf8))
  #expect(candidates[0].subtitle == "山间 · TMDB #1")
  #expect(candidates[1].subtitle == "Ye Qing · 海上 · TMDB #2")
}

@Test @MainActor func personFilmographyFilters() async throws {
  let archive = try JSONDecoder().decode(
    PersonArchive.self,
    from: Data(
      """
      {"id":"1","name":"叶青","original":"Ye Qing","photo":"","birthday":"1984-12-15",
       "birthplace":"杭州","aliases":["小叶"],"biography":"演员、导演。",
       "url":"https://www.themoviedb.org/person/1","works":[
       {"id":"10","title":"山间","kind":"movie","year":"2024","rating":"8.5",
        "role":"演员","character":"阿明","itemId":"clip","favorite":true},
       {"id":"10","title":"海上","kind":"tv","year":"2025","rating":"",
        "role":"导演","character":"","itemId":"","favorite":false}]}
      """.utf8))
  let local = archive.filtered(year: "2024", minimum: 8, kind: "movie", collected: true)
  #expect(local.first?.favorite == true)
  #expect(local.first?.subtitle == "电影 · 2024 · 8.5 分 · 演员 · 阿明")
  #expect(
    archive.filtered(year: "2025", minimum: 0, kind: "tv", collected: false).first?.title == "海上")
  #expect(archive.filtered(year: "", minimum: 1, kind: "", collected: false).isEmpty)
  #expect(archive.filtered(year: "", minimum: 9, kind: "", collected: true).isEmpty)
  #expect(archive.filtered(year: "2023", minimum: 0, kind: "", collected: true).isEmpty)
  #expect(archive.filtered(year: "", minimum: 0, kind: "tv", collected: true).isEmpty)
  #if os(macOS)
    let store = ShelfStore(client: PlaybackClient(address: "file:///offline"))
    try await render(
      NavigationStack { PersonFilmography(store: store, person: archive) },
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_PERSON_SNAPSHOT"])
  #endif
}

@Test @MainActor func separateFavoritesForNamesakes() throws {
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  let client = PlaybackClient(address: "file:///offline")
  let store = ShelfStore(client: client, storage: defaults)
  var request = ShelfCall()
  request.action = "favorite"
  request.favorite.kind = "person"
  request.favorite.name = "叶青"
  for identity in ["", "51", "52"] {
    request.favorite.tmdbPersonID = identity
    store.enqueue(request)
  }
  request.favorite.name = "Ye Qing"
  store.enqueue(request)
  #expect(store.data.favorites.count == 3)
  #expect(store.data.favorites.first?.displayName == "Ye Qing · TMDB #52")
  request.action = "unfavorite"
  store.enqueue(request)
  let restored = ShelfStore(client: client, storage: defaults)
  #expect(restored.data.favorites.map(\.tmdbPersonID) == ["51", ""])
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PEOPLE_URL"] != nil))
  @MainActor func livePersonDirectory() async throws {
    let address = try #require(ProcessInfo.processInfo.environment["MYMEDIA_PEOPLE_URL"])
    let client = PlaybackClient(address: address)
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let store = ShelfStore(client: client, storage: defaults)
    let people: [PersonCandidate] = try await client.directory(name: "Alex")
    #expect(people.map(\.id) == ["51", "52"])
    let profile: PersonArchive = try await client.directory(id: "51")
    #expect(profile.aliases == ["阿历克斯"])
    #expect(profile.works.map(\.favorite) == [true, false, true])
    let item = try #require(profile.works.first?.itemId)
    #expect(await store.available([item]).first?.id == item)
    await store.change("favorite", favorite: profile.favorite)
    #expect(store.pending.isEmpty)
    #expect(store.data.favorites.contains(profile.favorite))
    try await render(NavigationStack { PersonSearch(store: store, name: "Alex") })
    try await render(NavigationStack { PersonDetails(store: store, id: "51", name: "Alex") })
    await store.change("unfavorite", favorite: profile.favorite)
    #expect(!store.data.favorites.contains(profile.favorite))
    #expect(store.pending.isEmpty)
  }
#endif
