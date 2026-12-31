import Foundation
import MyMediaAPI
import SwiftUI
import Testing

@testable import MyMediaKit

private let firstID = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"
private let secondID = "00000000-1111-4222-8333-444444444444"

private func film(_ code: String, _ credits: [(String, String)]) throws -> Clip {
  let names = credits.map { $0.1 }.joined(separator: "、")
  let data = try JSONEncoder().encode(credits.map { ["id": $0.0, "name": $0.1] })
  let creditsJSON = try #require(String(data: data, encoding: .utf8))
  return Clip.with {
    $0.id = code
    $0.libraryID = "private-library"
    $0.libraryKind = "movie"
    $0.provider = "av"
    $0.title = "海岸"
    $0.externalID = code
    $0.playable = true
    $0.fields = [
      .with {
        $0.key = "actors"
        $0.value = names + "、其他演员"
      },
      .with {
        $0.key = "actresses"
        $0.value = names
      },
      .with {
        $0.key = "_actressCredits"
        $0.value = creditsJSON
      },
    ]
  }
}

@Test func actressLinksUseOnlyExplicitIdentitiesInCreditOrder() throws {
  var item = try film("demo", [(secondID, "甲"), (firstID, "甲"), (secondID, "重复"), ("broken", "乙")])
  #expect(
    item.actressCredits.map(\.id) == [UUID(uuidString: secondID)!, UUID(uuidString: firstID)!])
  #expect(item.actressCredits.map(\.name) == ["甲", "甲"])
  item.provider = "tmdb"
  #expect(item.actressCredits.isEmpty)
  item.provider = "av"
  item.fields.removeLast()
  #expect(item.actressCredits.isEmpty)
}

@Test @MainActor func actressWorksFollowIDAcrossRenamesWithoutMixingNamesOrLibraries() throws {
  let original = try film("A", [(firstID, "旧译名")])
  let renamed = try film("B", [(secondID, "乙"), (firstID, "新艺名")])
  let namesake = try film("C", [(secondID, "旧译名")])
  var otherLibrary = original
  otherLibrary.libraryID = "another-library"
  let target = try #require(original.actressCredits.first)
  let rows = CreditRows(
    client: PlaybackClient(address: "file:///offline"), person: target.person,
    role: "", items: [original, renamed, namesake, otherLibrary], actress: target)
  #expect(rows.matches.map(\.id) == ["A", "B"])
}

#if os(macOS)
  @Test @MainActor func actressProfileSendsTheSameIDForEveryPage() async throws {
    let firstFilm = try film("A", [(firstID, "林晴"), (secondID, "江月")])
    let nextFilm = try film("B", [(secondID, "江悦")])
    let actress = try #require(firstFilm.actressCredits.last)
    let client = PlaybackClient(address: "file:///offline")
    let store = ShelfStore(client: client)
    var calls = [CatalogClient.Request]()
    func load(_ request: CatalogClient.Request) async throws -> CatalogClient.Page {
      calls.append(request)
      return .with {
        $0.items = request.after.isEmpty ? [firstFilm] : [nextFilm]
        $0.next = request.after.isEmpty ? "next" : ""
      }
    }
    try await render(
      NavigationStack {
        CreditProfile(
          store: store, person: actress.person, actress: actress, fetchPage: load, year: "2026",
          minRating: "7")
      })
    #expect(calls.map(\.after) == ["", "next"])
    for request in calls {
      #expect(request.libraryID == firstFilm.libraryID && !request.allLibraries)
      #expect(request.query.isEmpty && request.searchGroup.isEmpty)
      #expect(request.sort == "release_desc" && !request.displayOnly)
      #expect(
        Dictionary(uniqueKeysWithValues: request.criteria.map { ($0.key, $0.value) }) == [
          "actressId": secondID, "year": "2026", "minRating": "7",
        ])
    }
  }

  @Test @MainActor func actressNamesRenderAsSeparateLinksOnPosterAndDetail() async throws {
    let item = try film("A", [(firstID, "林晴"), (secondID, "江月")])
    let data = """
      {"id":"manual:1","title":"合演作品","poster":"","backdrop":"","summary":"",
       "hidden":false,"custom":true,"owned":1,"missing":0,"items":[
        {"key":"a","title":"海岸","date":"2026-01-01","future":false,"versions":[
          {"id":"A","path":"A.mp4","playable":true}]}]}
      """
    let group = try JSONDecoder().decode(MovieSet.self, from: Data(data.utf8))
    let client = PlaybackClient(address: "file:///offline")
    try await render(
      NavigationStack {
        MovieSetContent(client: client, group: group, clips: ["A": item], failed: false, retry: {})
      }, snapshot: ProcessInfo.processInfo.environment["MYMEDIA_ACTRESS_SNAPSHOT"])
    try await render(NavigationStack { CastStrip(store: ShelfStore.shared(client), item: item) })
  }
#endif

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_ACTRESS_ITEMS"] != nil))
func actressQueriesMatchLibraryCredits() async throws {
  let env = ProcessInfo.processInfo.environment
  let client = CatalogClient(try #require(env["MYMEDIA_ACTRESS_URL"]))
  let ids = try #require(env["MYMEDIA_ACTRESS_ITEMS"]).split(separator: ",").map(String.init)
  let clips = try await client.clips(ids)
  try #require(!clips.isEmpty && clips.count == ids.count)
  let credits = Dictionary(grouping: clips.flatMap(\.actressCredits), by: \.id)
  try #require(!credits.isEmpty)
  for (id, entries) in credits {
    let credit = try #require(entries.first)
    let expected = Set(clips.filter { $0.actressCredits.contains { $0.id == id } }.map(\.id))
    var request = credit.request(CatalogRules())
    var pages = CatalogPages()
    repeat {
      request.after = pages.next
      let response = try await client.fetch(request)
      if request.after.isEmpty {
        pages.receive(response)
      } else {
        pages.append(response, after: request.after)
      }
    } while !pages.next.isEmpty
    #expect(Set(pages.items.map(\.id)) == expected)
    #expect(pages.items.allSatisfy { $0.actressCredits.contains { $0.id == id } })
  }
}

@Test func actressPortraitUsesLibraryIdentityAndKeepsLegacyNamesLocal() throws {
  let client = PlaybackClient(address: "https://example.test/media")
  let id = try #require(UUID(uuidString: firstID))
  let url = try ActressPortrait.identity(id).url(for: client)
  #expect(url.absoluteString == "https://example.test/media/api/actresses/portrait?id=\(firstID)")
  let name = "甲 & 乙"
  let favorite = try ActressPortrait.favoriteName(name).url(for: client)
  #expect(favorite.path == url.path)
  #expect(
    URLComponents(url: favorite, resolvingAgainstBaseURL: false)?.queryItems == [
      URLQueryItem(name: "name", value: name)
    ])
  #expect(throws: URLError.self) {
    try ActressPortrait.identity(id).url(for: PlaybackClient(address: "file:///offline"))
  }
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PORTRAIT_ITEM"] != nil))
  @MainActor func actressPortraitRendersFromLocalCache() async throws {
    struct Record: Decodable { let photo: String }
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_ACTRESS_URL"])
    let item = try #require(env["MYMEDIA_PORTRAIT_ITEM"])
    let clips = try await CatalogClient(address).clips([item])
    let clip = try #require(clips.first)
    let client = PlaybackClient(address: address)
    try #require(!clip.actressCredits.isEmpty)
    for credit in clip.actressCredits {
      let url = try ActressPortrait.identity(credit.id).url(for: client)
      let record: Record = try await client.directoryRecord(at: url)
      let local = try #require(client.portraitURL(record.photo))
      let (bytes, response) = try await URLSession.shared.data(from: local)
      #expect(response.mimeType == "image/webp")
      #expect(bytes.starts(with: Data("RIFF".utf8)))
    }
    try await render(
      NavigationStack { CastStrip(store: ShelfStore.shared(client), item: clip) }
        .preferredColorScheme(.dark),
      snapshot: env["MYMEDIA_PORTRAIT_SNAPSHOT"])
  }
#endif
