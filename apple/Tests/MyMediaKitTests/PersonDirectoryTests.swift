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
  #expect(PersonCandidate.uniqueID("叶青", in: candidates) == nil)
  #expect(PersonCandidate.uniqueID("yeqing", in: candidates) == "2")
  #expect(PersonCandidate.uniqueID("叶", in: candidates) == nil)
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
    let roles: [CharacterCandidate] = try await client.directory(
      name: "Pilot", resource: .characters)
    #expect(roles.map(\.id) == ["81", "82"])
    let role: CharacterArchive = try await client.directory(id: "81", resource: .characters)
    #expect(role.works.first?.episodes == "1,3")
    #expect(role.people.map(\.role) == ["普通话配音", "粤语配音"])
    let cast: [CreditLink] = try await client.directory(id: "1", resource: .cast)
    #expect(cast.first?.target == role.favorite)
    await store.change("favorite", favorite: role.favorite)
    #expect(store.data.favorites.contains(role.favorite))
    try await render(NavigationStack { CharacterSearch(store: store, name: "Pilot") })
    try await render(NavigationStack { CharacterDetails(store: store, id: "81", name: "Pilot") })
    try await render(NavigationStack { CharacterRecord(store: store, profile: role) })
    try await render(NavigationStack { CharacterCast(store: store, id: "1", title: "North") })
    await store.change("unfavorite", favorite: role.favorite)
    #expect(!store.data.favorites.contains(role.favorite))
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

@Test func localCreditLinksRespectIdentitiesAndLocks() throws {
  var clip = Clip()
  clip.provider = "tmdb"
  clip.fields = [
    .with {
      $0.key = "actors"
      $0.value = "晓"
    },
    .with {
      $0.key = "_credits"
      $0.value =
        #"[{"id":"1","name":"晓","role":"actors","character":"远"},{"id":"2","name":"晓","role":"actors"}]"#
    },
  ]
  let actors = Favorite.matches("晓", group: "person", clips: [clip])
  #expect(actors.map(\.tmdbPersonID) == ["1", "2"])
  #expect(actors.compactMap { $0.lookupURL?.path } == ["/person/1", "/person/2"])
  let first = try #require(actors.first)
  #expect(first.credits(clip) == ["actors"])
  #expect(first.availableRoles(in: [clip, clip]) == ["actors"])
  clip.fields.append(
    .with {
      $0.key = "characters"
      $0.value = "远"
    })
  let counterpart = try #require(first.counterparts(clip).first)
  #expect(counterpart.name == "远" && counterpart.counterparts(clip) == [first])
  clip.fields.removeLast()
  clip.locked = ["actors"]
  #expect(first.credits(clip).isEmpty)
  #expect(Favorite.people(clip).first?.tmdbPersonID == "")
  clip.locked = []
  clip.provider = "bangumi"
  clip.fields[0].key = "characters"
  clip.fields[1].value = #"[{"id":"2","name":"晓","role":"主角","actors":[]}]"#
  let character = try #require(Favorite.people(clip).first)
  #expect(character.displayName == "晓 · Bangumi #2")
  #expect(character.credits(clip) == ["characters"])
  var other = character
  other.bangumiCharacterID = "3"
  #expect(!character.matchesIdentity(other))
  #expect(other.credits(clip).isEmpty)
}

#if os(macOS)
  @Test @MainActor func characterDirectoryContentsAndFavoriteChanges() async throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let client = PlaybackClient(address: "file:///offline")
    let store = ShelfStore(client: client, storage: defaults)
    let profile = CharacterArchive(
      id: "41", name: "晓", summary: "前往群岛的飞行员。", photo: "",
      aliases: ["小晓", "Akira"],
      works: [
        .init(id: "10", title: "群岛", role: "主角", episodes: "1、3", itemId: "local"),
        .init(id: "11", title: "远行", role: "配角", episodes: "", itemId: ""),
      ],
      people: [
        .init(id: "21", name: "杨", work: "10", title: "群岛", role: "普通话配音"),
        .init(id: "22", name: "林", work: "11", title: "远行", role: "粤语配音"),
      ])
    let other = CharacterArchive(
      id: "42", name: "晓", summary: "", photo: "", aliases: [], works: [], people: [])
    var call = ShelfCall()
    call.action = "favorite"
    call.favorite = profile.favorite
    store.enqueue(call)
    #expect(store.data.favorites.contains(where: profile.favorite.matchesIdentity))
    #expect(!store.data.favorites.contains(where: other.favorite.matchesIdentity))
    store.message = "等待同步"
    try await render(
      NavigationStack { CharacterRecord(store: store, profile: profile) },
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_CHARACTER_SNAPSHOT"])
    call.action = "unfavorite"
    store.enqueue(call)
    #expect(!store.data.favorites.contains(where: profile.favorite.matchesIdentity))
    try await render(NavigationStack { CharacterRecord(store: store, profile: other) })
    try await render(NavigationStack { CreditProfile(store: store, person: profile.favorite) })
  }

  @Test @MainActor func characterDirectoryOfflinePages() async throws {
    let store = ShelfStore(client: PlaybackClient(address: "file:///offline"))
    try await render(
      NavigationStack {
        HStack {
          CharacterSearch(store: store, name: "晓")
          CharacterDetails(store: store, id: "41", name: "晓")
          CharacterCast(store: store, id: "10", title: "群岛")
        }
      })
  }

  @Test @MainActor func identifiedCastNavigationRows() async throws {
    let client = PlaybackClient(address: "file:///offline")
    let store = ShelfStore(client: client)
    var film = Clip()
    film.id = UUID().uuidString
    film.provider = "tmdb"
    film.title = "群岛"
    film.fields = [
      .with {
        $0.key = "actors"
        $0.value = "林"
      },
      .with {
        $0.key = "characters"
        $0.value = "晓"
      },
      .with {
        $0.key = "_credits"
        $0.value = #"[{"id":"11","name":"林","role":"actors","character":"晓"}]"#
      },
    ]
    let entries = Favorite.people(film)
    let person = try #require(entries.first { $0.kind == "person" })
    let role = try #require(entries.first { $0.kind == "character" })
    #expect(person.counterparts(film) == [role])
    #expect(role.counterparts(film) == [person])
    try await render(
      NavigationStack {
        List {
          CreditRows(client: client, person: person, role: "actors", items: [film])
          CreditRows(client: client, person: role, role: "", items: [film])
        }
      })
    try await render(NavigationStack { CreditProfile(store: store, person: person) })
    try await render(NavigationStack { CreditProfile(store: store, person: role) })
  }
#endif

@Test @MainActor func creditGroupsKeepSeparateWorksWithTheSameTitle() {
  var first = Clip()
  first.id = "1"
  first.title = "同名"
  first.workKey = "series"
  var second = first
  second.id = "2"
  var other = first
  other.id = "3"
  other.workKey = "movie"
  #expect(CreditRows.groups([first, other, second]) == [[first, second], [other]])
}

@Test func personWebsiteRequiresCanonicalTMDBPersonID() {
  var person = Favorite()
  person.kind = "person"
  person.name = "琳恩"
  for invalid in ["", "../123", "0", "001", "+1", "18446744073709551616"] {
    person.tmdbPersonID = invalid
    #expect(person.lookupURL == nil)
  }
  person.tmdbPersonID = "123"
  #expect(person.lookupURL?.absoluteString == "https://www.themoviedb.org/person/123")
  person.kind = "work"
  #expect(person.lookupURL == nil)
}

@Test func favoritePreviewGroupsVerifiedCreditsWithoutFetchingMorePages() async throws {
  let person = Favorite.with {
    $0.kind = "person"
    $0.name = "林遥"
    $0.tmdbPersonID = "42"
  }
  let items = (0...8).map { index in
    Clip.with {
      $0.id = "clip-\(index)"
      $0.provider = "tmdb"
      $0.workKey = index < 3 ? "series" : "work-\(index)"
      $0.fields = [
        .with {
          $0.key = "actors"
          $0.value = "林遥"
        },
        .with {
          $0.key = "_credits"
          $0.value =
            index == 0
            ? #"[{"id":"7","name":"林遥","role":"actors"}]"#
            : #"[{"id":"42","name":"林遥","role":"actors"}]"#
        },
      ]
    }
  }
  let catalog = CatalogClient { request in
    #expect(request.query == person.name && request.searchGroup == "person")
    #expect(request.after.isEmpty && request.allLibraries)
    return .with {
      $0.items = items
      $0.next = "more"
    }
  }
  let preview = try await person.previewWorks(in: catalog)
  #expect(preview.map(\.id) == [1, 3, 4, 5, 6, 7].map { "clip-\($0)" })
  let work = Favorite.work(items[0])
  #expect(try await work.previewWorks(in: catalog).isEmpty)
}

#if os(macOS)
  @Test @MainActor func favoriteCollectionRendersSingleAndMixedShelves() async throws {
    let env = ProcessInfo.processInfo.environment
    let proof = env["MYMEDIA_FAVORITES_PROOF"]
    let address = env["MYMEDIA_FAVORITES_FIXTURE"] ?? "file:///favorites-\(UUID().uuidString)"
    let store = ShelfStore(client: PlaybackClient(address: address))
    let people = ["林遥", "陈舟", "许星河", "安德烈·亚历山大·佩特洛夫"].map { name in
      Favorite.with {
        $0.kind = "person"
        $0.name = name
      }
    }
    let items = ["潮汐", "夜航", "山海之间", "远行", "冬日来信"].enumerated().map { index, name in
      Clip.with {
        $0.id = String(index)
        $0.title = name
        $0.playable = true
        $0.thumbnail = "/\(index).png"
        $0.fields = [
          .with {
            $0.key = "actors"
            $0.value = people[0].name
          },
          .with {
            $0.key = "date"
            $0.value = String(2025 - index)
          },
        ]
      }
    }
    let catalog = CatalogClient { _ in .with { $0.items = items } }
    for single in [true, false] {
      var style = AppearanceSettings()
      style.appearance = single ? .dark : .light
      for compact in [false, true] {
        let collection = FavoriteCollection(
          store: store, favorites: single ? [people[0]] : people + items.map(Favorite.work),
          cards: Dictionary(uniqueKeysWithValues: items.map { ($0.id, $0) }), catalog: catalog,
          compact: compact)
        let view = NavigationStack { ScrollView { collection } }.mediaPanelTheme()
          .mediaAppearance(style).frame(width: compact ? 375 : 960)
        let file = (compact ? "/compact-" : "/") + (single ? "person.png" : "mixed.png")
        try await render(view, snapshot: proof.map { $0 + file })
      }
    }
  }
#endif
