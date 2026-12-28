#if os(macOS)
  import AppKit
  import Foundation
  import MyMediaAPI
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @MainActor
  struct LibraryViewRegressionShelf {
    private let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    private let library = UUID().uuidString

    private func movie(_ title: String) -> Clip {
      .with {
        $0.id = UUID().uuidString
        $0.libraryID = library
        $0.libraryKind = "movie"
        $0.title = title
        $0.playable = true
      }
    }

    private func field(_ name: String, _ value: String) -> Mymedia_V1_FieldValue {
      .with {
        $0.key = name
        $0.value = value
      }
    }

    @Test func preselectedLibraryRestoresTheWarmPageWhenDirectoryLookupIsOffline() async throws {
      let source = Mymedia_V1_Library.with {
        $0.id = library
        $0.kind = "movie"
        $0.name = "周末电影"
      }
      let query = CatalogQuery.desktopLibrary(library, kind: source.kind, rules: CatalogRules())
      let locations = CatalogLocations()
      locations.save(query, y: 150, batches: 1)
      let previews = CatalogPreviewStore.shared
      let page = Mymedia_V1_CatalogResponse.with { response in
        response.items = (1...24).map { movie("影片 \($0)") }
      }
      previews.save(page, endpoint: client.address, query: query)
      defer { previews.save(.init(), endpoint: client.address, query: query) }
      let panel = LibraryRegressionWindow(
        MediaHome(address: client.address, selectedID: library, visibleLibraries: [source])
          .environment(\.catalogLocations, locations))
      defer { panel.unmount() }
      try await panel.wait {
        panel.controls(NSScrollView.self).contains { abs($0.contentView.bounds.minY - 150) < 1 }
      }
      #expect(previews.read(endpoint: client.address, query: query)?.items == page.items)
      #expect(previews.read(endpoint: client.address + "-other", query: query) == nil)
    }

    @Test func privateTitlesKeepTheirIdentifierAndOnlyUseServerGalleryRoutes() async throws {
      var item = movie("TEST-079")
      item.provider = "av"
      item.fields = [
        field("title", "远山"),
        field("movieSeries", "四季"),
        field("gallery", "/images/one.jpg\n/images/../two.jpg\nhttps://invalid.example/third.jpg"),
        field("tags", "城市、旅行"),
      ]
      let photos = item.detail("gallery").components(separatedBy: .newlines)
        .compactMap { item.detailImage($0, client: client) }
      #expect(photos.map(\.absoluteString) == [client.address + "/images/one.jpg"])
      #expect(item.privateWorkTitle == "远山" && item.display == "TEST-079")
      var queries = [Mymedia_V1_CatalogRequest]()
      try await render(
        NavigationStack {
          VStack {
            DetailHero(
              client: client, item: item, episodes: [item], position: 90,
              play: { _ in Issue.record("Opening details must not autoplay") },
              controls: { EmptyView() })
            WorkExtras(client: client, library: library, item: item) { _, request in
              queries.append(request)
              return Mymedia_V1_CatalogResponse()
            }
          }
        })
      #expect(queries.map(\.libraryID) == [library])
      #expect(queries.first?.criteria.contains { $0.key == "tags" && $0.value == "城市" } == true)
    }

    @Test func onePersonCanHaveMultipleRolesAndTwoCharactersInOneWork() async throws {
      var film = movie("时光旅人")
      film.provider = "tmdb"
      film.favorite = true
      film.fields = [
        field("actors", "方木"),
        field("directors", "方木"),
        field("characters", "旅人、向导"),
        .with {
          $0.key = "_credits"
          $0.value = """
            [
              {"id":"12","name":"方木","role":"actors","character":"旅人"},
              {"id":"12","name":"方木","role":"actors","character":"向导"},
              {"id":"12","name":"方木","role":"directors"}
            ]
            """
        },
      ]
      let person = try #require(Favorite.people(film).first { $0.tmdbPersonID == "12" })
      #expect(person.availableRoles(in: [film]) == ["actors", "directors"])
      #expect(Set(person.counterparts(film).map(\.name)) == ["旅人", "向导"])
      var calls = [Mymedia_V1_CatalogRequest]()
      let store = ShelfStore(client: client)
      try await render(
        NavigationStack {
          CreditProfile(store: store, person: person) { request in
            calls.append(request)
            return .with { $0.items = [film] }
          }
        })
      #expect(calls.map(\.query) == [person.name])
      #expect(calls.first?.searchGroup == "person" && calls.first?.allLibraries == true)
    }

    @Test func titleSortedShelfRestoresItsOwnOffsetAlongsideMovieCollections() async throws {
      let items = (1...20).map { movie($0.isMultiple(of: 2) ? "Alpha \($0)" : "Beta \($0)") }
      let group = MovieSet(
        id: UUID().uuidString, title: "远行系列", poster: "", backdrop: "", summary: "",
        hidden: false, custom: true, owned: 0, missing: 1,
        items: [.init(key: "travel", title: "远行", date: "2025", future: false, versions: [])])
      let query = CatalogQuery(library: library, search: "", filter: "")
      let other = CatalogQuery(library: library + "-other", search: "", filter: "")
      let locations = CatalogLocations()
      locations.save(query, y: 180, batches: 2, byTitle: true)
      locations.save(other, y: 70, batches: 1)
      let store = ShelfStore(client: client)
      let panel = LibraryRegressionWindow(
        NavigationStack {
          ShelfPosterGrid(
            row: HomeRow(.recent), store: store, items: items, loading: false, library: library,
            groups: [group], query: query, batches: 2)
        }.environment(\.catalogLocations, locations))
      defer { panel.unmount() }
      try await panel.wait {
        panel.controls(NSScrollView.self).contains { abs($0.contentView.bounds.minY - 180) < 1 }
      }
      #expect(locations.read(query)?.byTitle == true)
      #expect(locations.read(other)?.offset == 70)
      let index = await PosterIndexCache.shared.index(for: items.map(PosterIndex.Title.init))
      #expect(index.keys == ["A", "B"])
      #expect(index.ids.first == items[1].id)
      #expect(index.first["B"] == items[0].id)
    }
  }
#endif
