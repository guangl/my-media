import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

@Test func workCoversRespectTypeAndFavoriteWithoutHidingSiblings() throws {
  let work = WorkGroup(
    id: "title/星港", title: "星港",
    items: [
      .init(
        id: "series", title: "星港", year: "2020", kind: "series", files: 12, edited: false,
        saved: false),
      .init(
        id: "movie", title: "星港：归途", year: "2024", kind: "movie", files: 2, edited: true,
        saved: true),
    ])
  #expect(work.kinds == ["movie", "series"])
  #expect(work.subtitle == "电影 · 剧集 · 2 部")
  #expect(work.cover(kind: "", favorites: true)?.id == "movie")
  #expect(work.cover(kind: "series", favorites: false)?.files == 12)
  #expect(work.cover(kind: "", favorites: false)?.id == "series")
}

@Test func savedWorkSurvivesMissingMedia() {
  let work = WorkGroup(id: UUID().uuidString, title: "星港", items: [], saved: true)
  #expect(work.display == "星港")
  #expect(work.subtitle == "暂无可用片源")
  #expect(work.cover(kind: "", favorites: true) == nil)
}

#if os(macOS)
  @Test @MainActor func workScreensHandleUnavailableServer() async throws {
    let client = PlaybackClient(address: "file:///offline")
    try await render(NavigationStack { WorkBrowser(client: client) })
    try await render(NavigationStack { WorkDetail(client: client, item: "missing") })
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_WORKS_URL"] != nil))
  @MainActor func browseWorkFixture() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_WORKS_URL"]))
    let page = try await client.works(WorkQuery(search: "蜘蛛侠"))
    let group = try #require(page.groups.first { $0.title == "蜘蛛侠" })
    #expect(group.kinds == ["movie", "series", "anime"])
    _ = try #require(UUID(uuidString: group.id))
    let detail = try await client.works(WorkQuery(work: group.id))
    #expect(detail.groups.first?.id == group.id)
    let clips = try await client.clips(group.items.map(\.id))
    #expect(clips.count == 3)
    let folder = env["MYMEDIA_WORKS_SNAPSHOTS"]
    try await render(
      NavigationStack { WorkBrowser(client: client) },
      snapshot: folder.map { $0 + "/works.png" })
    try await render(
      NavigationStack { WorkDetail(client: client, work: group.id) },
      snapshot: folder.map { $0 + "/detail.png" })
  }
#endif
