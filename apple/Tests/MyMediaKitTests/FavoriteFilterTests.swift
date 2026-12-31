import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

private func savedWork(_ id: String, title: String) -> Favorite {
  .work(
    Clip.with {
      $0.id = id
      $0.title = title
    })
}

private func savedPerson(_ id: String) -> Favorite {
  Favorite.with {
    $0.kind = "person"
    $0.name = "星河"
    $0.tmdbPersonID = id
  }
}

@Test func favoriteSearchKeepsMissingWorksAndNamesakesDistinct() {
  let missing = savedWork("offline", title: "星河来信")
  let people = [savedPerson("21"), savedPerson("72")]
  let favorites = [missing] + people + [Favorite.with { $0.kind = "character" }]
  var filter = FavoriteFilter(search: " 星河\n", order: .name)
  #expect(filter.results(in: favorites, cards: [:]).count == 3)
  filter.scope = .works
  #expect(filter.results(in: favorites, cards: [:]) == [missing])
  filter.scope = .people
  #expect(filter.results(in: favorites, cards: [:]) == people)
  filter.search = "无匹配"
  #expect(filter.results(in: favorites, cards: [:]).isEmpty)
  filter.showAll()
  #expect(!filter.filtering)
  #expect(filter.order == .name)
  #expect(filter.results(in: favorites, cards: [:]).count == 3)
}

@Test func favoriteSearchIncludesSavedAndCurrentTitles() {
  let saved = savedWork("one", title: "旧译名")
  let card = Clip.with {
    $0.id = saved.itemID
    $0.title = "Blue Planet"
    $0.series = "蓝色星球"
  }
  for term in ["  blue ", "星球", "译名"] {
    let filter = FavoriteFilter(search: term)
    #expect(filter.results(in: [saved], cards: [card.id: card]) == [saved])
  }
  #expect(FavoriteFilter(search: "blue").results(in: [saved], cards: [:]).isEmpty)
}

@Test func favoriteOrderUsesDisplayedNamesAndKeepsCollectionOrderIntact() {
  let newest = savedWork("new", title: "A")
  let middle = savedWork("middle", title: "Episode 2")
  let oldest = savedWork("old", title: "Episode 12")
  let items = [newest, middle, oldest]
  let card = Clip.with {
    $0.id = newest.itemID
    $0.title = "Episode 10"
  }
  let cards = [card.id: card]
  var filter = FavoriteFilter(search: " \n ")
  #expect(filter.results(in: items, cards: cards) == items)
  filter.order = .oldest
  #expect(filter.results(in: items, cards: cards) == [oldest, middle, newest])
  filter.order = .name
  #expect(filter.results(in: items, cards: cards) == [middle, newest, oldest])
  filter.order = .newest
  #expect(filter.results(in: items, cards: cards) == items)
}

#if os(macOS)
  @Test @MainActor func favoriteSearchShowsLocalResultsWithoutRequestingProfilePreviews()
    async throws
  {
    let client = PlaybackClient(address: "file:///favorites-\(UUID().uuidString)")
    let store = ShelfStore(client: client)
    let catalog = CatalogClient { _ in
      Issue.record("筛选出的单人结果不需要额外读取参与作品")
      return .init()
    }
    let favorites = [savedWork("one", title: "夏日"), savedPerson("21")]
    for term in ["星河", "夜航"] {
      let collection = FavoriteCollection(
        store: store, favorites: favorites, cards: [:], catalog: catalog, compact: true,
        filter: FavoriteFilter(search: term, scope: .people))
      try await render(NavigationStack { ScrollView { collection } }.frame(width: 340))
    }
  }
#endif

struct FavoriteFilterTests {
  private func person(_ name: String, id: String) -> Favorite {
    .with {
      $0.kind = "person"
      $0.name = name
      $0.tmdbPersonID = id
    }
  }

  private func work(_ name: String, id: String) -> Favorite {
    .with {
      $0.kind = "work"
      $0.name = name
      $0.itemID = id
    }
  }

  @Test func matchesSavedNameBeforeLoadingAndBothCurrentNamesAfterRefresh() {
    let saved = work("远行", id: "series")
    let item = Clip.with {
      $0.id = saved.itemID
      $0.title = "Into the Night"
      $0.series = "夜航"
    }
    let cards = [item.id: item]
    var filter = FavoriteFilter(search: "  远行\n")
    #expect(filter.results(in: [saved], cards: [:]) == [saved])
    #expect(filter.results(in: [saved], cards: cards) == [saved])
    for query in ["夜航", "NIGHT", " \n"] {
      filter.search = query
      #expect(filter.results(in: [saved], cards: cards) == [saved])
    }
  }

  @Test func categoryAndSearchPreserveDistinctPeopleWithTheSameName() {
    let movie = work("林遥传", id: "1")
    let people = [person("林遥", id: "8"), person("林遥", id: "3")]
    let rows = [movie, person("安然", id: "1")] + people
    var filter = FavoriteFilter(search: "林遥", scope: .people, order: .name)
    let result = filter.results(in: rows, cards: [:])
    #expect(result == people)
    filter.scope = .works
    #expect(filter.results(in: rows, cards: [:]) == [movie])
    filter.search = "安然"
    let empty = filter.results(in: rows, cards: [:])
    #expect(empty.isEmpty)
    let restored = FavoriteFilter().results(in: rows, cards: [:])
    #expect(restored == rows)
  }

  @Test func sortsEachSectionByCollectionOrderOrDisplayedNameIncludingMissingCards() {
    let first = work("A10", id: "first")
    let second = work("Z", id: "second")
    let last = work("A4", id: "last")
    let newest = person("Zoe", id: "1")
    let oldest = person("Amy", id: "2")
    let rows = [first, newest, second, oldest, last]
    let byAge = FavoriteFilter(order: .oldest).results(in: rows, cards: [:])
    #expect(byAge.filter { $0.kind == "work" } == [last, second, first])
    #expect(byAge.filter { $0.kind == "person" } == [oldest, newest])
    let clip = Clip.with {
      $0.id = second.itemID
      $0.title = "A2"
    }
    let byName = FavoriteFilter(order: .name).results(in: rows, cards: [clip.id: clip])
    #expect(byName.filter { $0.kind == "work" } == [second, last, first])
    #expect(byName.filter { $0.kind == "person" } == [oldest, newest])
  }

  #if os(macOS)
    @Test @MainActor func narrowingToOnePersonDoesNotLoadUnrelatedCatalogPreviews() async throws {
      let store = ShelfStore(client: PlaybackClient(address: "file:///favorites-\(UUID())"))
      let favorites = [person("林遥", id: "42"), work("夜航", id: "series")]
      let catalog = CatalogClient { _ in
        Issue.record("Filtering favorites must stay local")
        return .init()
      }
      for query in ["林遥", "没有结果"] {
        let collection = FavoriteCollection(
          store: store, favorites: favorites, cards: [:], catalog: catalog, compact: true,
          filter: FavoriteFilter(search: query, scope: .people))
        try await render(NavigationStack { ScrollView { collection } }.frame(width: 320))
      }
    }
  #endif
}
