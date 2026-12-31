import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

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
    var filter = FavoriteFilter(query: "  远行\n")
    #expect(filter.results(in: [saved], cards: [:]).works == [saved])
    #expect(filter.results(in: [saved], cards: cards).works == [saved])
    for query in ["夜航", "NIGHT", " \n"] {
      filter.query = query
      #expect(filter.results(in: [saved], cards: cards).works == [saved])
    }
  }

  @Test func categoryAndSearchPreserveDistinctPeopleWithTheSameName() {
    let movie = work("林遥传", id: "1")
    let people = [person("林遥", id: "8"), person("林遥", id: "3")]
    let rows = [movie, person("安然", id: "1")] + people
    var filter = FavoriteFilter(query: "林遥", scope: .people, order: .name)
    let result = filter.results(in: rows, cards: [:])
    #expect(result.works.isEmpty)
    #expect(result.people == people)
    filter.scope = .works
    #expect(filter.results(in: rows, cards: [:]).works == [movie])
    #expect(filter.results(in: rows, cards: [:]).people.isEmpty)
    filter.query = "安然"
    let empty = filter.results(in: rows, cards: [:])
    #expect(empty.people.isEmpty && empty.works.isEmpty)
    let restored = FavoriteFilter().results(in: rows, cards: [:])
    #expect(restored.works == [movie])
    #expect(restored.people == Array(rows.dropFirst()))
  }

  @Test func sortsEachSectionByCollectionOrderOrDisplayedNameIncludingMissingCards() {
    let first = work("A10", id: "first")
    let second = work("Z", id: "second")
    let last = work("A4", id: "last")
    let newest = person("Zoe", id: "1")
    let oldest = person("Amy", id: "2")
    let rows = [first, newest, second, oldest, last]
    let byAge = FavoriteFilter(order: .oldest).results(in: rows, cards: [:])
    #expect(byAge.works == [last, second, first])
    #expect(byAge.people == [oldest, newest])
    let clip = Clip.with {
      $0.id = second.itemID
      $0.title = "A2"
    }
    let byName = FavoriteFilter(order: .name).results(in: rows, cards: [clip.id: clip])
    #expect(byName.works == [second, last, first])
    #expect(byName.people == [oldest, newest])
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
          filter: FavoriteFilter(query: query, scope: .people))
        try await render(NavigationStack { ScrollView { collection } }.frame(width: 320))
      }
    }
  #endif
}
