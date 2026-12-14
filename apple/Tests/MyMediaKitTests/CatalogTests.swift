import SwiftData
import Testing

@testable import MyMediaKit

@Test @MainActor func cursorMatchesBinaryOrder() throws {
  let config = ModelConfiguration(isStoredInMemoryOnly: true, cloudKitDatabase: .none)
  let store = try ModelContainer(for: LibraryCard.self, configurations: config)
  let context = store.mainContext
  let ids = ["a2", "a10", "a11", "a1", "a3"]
  for id in ids { context.insert(LibraryCard(id: id, title: id)) }
  try context.save()
  var seen: [String] = []
  for _ in ids {
    let rows = try LibraryCard.page(context, after: seen.last ?? "", limit: 0)
    #expect(rows.count == 1)
    seen.append(try #require(rows.first?.stableID))
  }
  #expect(seen == ids.sorted())
  #expect(try LibraryCard.page(context, after: "a3").isEmpty)
}

@Test func browsePagesKeepOnlyCurrentItems() {
  var pages = CatalogPages()
  pages.move(back: true)
  pages.move(back: false)
  #expect(pages.number == 1)
  var page = Mymedia_V1_CatalogResponse()
  for index in 1...3 {
    var clip = Clip()
    clip.id = String(index)
    page.items = [clip]
    page.next = index == 3 ? "" : clip.id
    pages.receive(page)
    #expect(pages.items == [clip])
    pages.move(back: false)
    if index < 3 {
      #expect(pages.items.isEmpty)
      #expect(pages.cursor == clip.id)
    }
  }
  #expect(pages.number == 3)
  #expect(pages.items.first?.id == "3")
  pages.move(back: true)
  #expect(pages.cursor == "1")
  #expect(pages.next.isEmpty)
  pages.move(back: true)
  #expect(pages.cursor.isEmpty)
}

@Test func queryScopesCursors() {
  let query = CatalogQuery(library: "movie", search: "天空", filter: "ready")
  let request = query.request(after: "cursor")
  #expect(request.skipStats)
  #expect(request.libraryID == "movie")
  #expect(request.query == "天空")
  #expect(request.filter == "ready")
  #expect(request.after == "cursor")
  #expect(query != CatalogQuery(library: "tv", search: "天空", filter: "ready"))
  #expect(query != CatalogQuery(library: "movie", search: "", filter: "ready"))
  #expect(query != CatalogQuery(library: "movie", search: "天空", filter: ""))
}

@Test func posterVariantsPreserveVersionAndFallback() {
  var clip = Clip()
  clip.thumbnail = "/images/catalog/frame.webp"
  #expect(clip.artwork(width: 240) == clip.thumbnail)
  clip.thumbnail = "/images/posters/abc-480-q82-v1.webp"
  #expect(clip.hasPoster)
  #expect(clip.artwork(width: 240) == "/images/posters/abc-240-q82-v1.webp")
  #expect(clip.artwork(width: 960) == "/images/posters/abc-960-q82-v1.webp")
  clip.thumbnail = "/images/posters/def-480-q82-v1.webp"
  #expect(clip.artwork(width: 240) == "/images/posters/def-240-q82-v1.webp")
}
