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
