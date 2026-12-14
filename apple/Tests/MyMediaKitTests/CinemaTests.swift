import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

@Test @MainActor func cinemaTitlesAndImagesRespectSource() throws {
  let client = PlaybackClient(address: "http://127.0.0.1:1/media")
  #expect(CinemaAppearance.light.scheme == .light)
  #expect(CinemaAppearance.dark.scheme == .dark)
  #expect(CinemaAppearance.system.scheme == nil)
  #expect(Cinema.tint(.light) != Cinema.tint(.dark))
  #expect(Cinema.surface(.light) != Cinema.surface(.dark))
  var item = Clip()
  item.title = "深海"
  item.fields = [
    .with {
      $0.key = "date"
      $0.value = "2026-12-10"
    },
    .with {
      $0.key = "genres"
      $0.value = "动画"
    },
    .with {
      $0.key = "backdrop"
      $0.value = "/images/banner.webp"
    },
  ]
  #expect(item.cinemaMetadata == "2026  ·  动画")
  #expect(item.backdrop(client)?.absoluteString == "http://127.0.0.1:1/media/images/banner.webp")
  item.fields[2].value = "https://unknown.invalid/image.jpg"
  #expect(item.backdrop(client) == nil)
  item.fields[2].value = "https://image.tmdb.org/t/p/w500/example.jpg"
  #expect(item.backdrop(client)?.path == "/t/p/w1280/example.jpg")
  item.progress.position = 3
  item.progress.duration = 124
  let card = HomeTile(item: item, client: client, resume: true)
  #expect(card.caption == "剩余 3 分钟")
  #expect(HomeTile(item: item, client: client, resume: false).caption == "2026")
}

#if os(macOS)
  @Test @MainActor func welcomeValidatesBeforeStoringAddress() async {
    let state = WelcomeConnection()
    let url = "http://127.0.0.1:8787/server/"
    #expect(await state.check("invalid") == nil)
    #expect(!state.message.isEmpty && !state.busy)
    let failed = await state.check(url) { _ in throw URLError(.timedOut) }
    #expect(failed == nil && !state.message.isEmpty)
    for databaseState in ["unconfigured", "unavailable", "connected"] {
      let target = await state.check(url) { _ in
        #expect(state.busy)
        let duplicate = await state.check(url)
        #expect(duplicate == nil)
        return ServiceStatus(.with { $0.database = databaseState })
      }
      #expect(target == nil && !state.busy)
      if databaseState == "unavailable" {
        #expect(state.setup == nil)
      } else {
        #expect(state.setup?.path == "/server/setup")
      }
    }
    state.reset()
    #expect(state.setup == nil && state.message.isEmpty)
  }

  @Test @MainActor func macStartsWithALocalConnection() async throws {
    #expect(try MacWelcome.endpoint(" http://127.0.0.1:8787/ ") == "http://127.0.0.1:8787")
    #expect(throws: URLError.self) { try MacWelcome.endpoint("file:///private/data") }
    #expect(throws: URLError.self) { try MacWelcome.endpoint("https://name:password@local") }
    try await render(
      MacWelcome(), snapshot: ProcessInfo.processInfo.environment["MYMEDIA_WELCOME_PROOF"])
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYBACK_URL"] != nil))
  @MainActor func cinemaNavigationAndProgramDetails() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let client = PlaybackClient(address: address)
    let welcome = WelcomeConnection()
    #expect(await welcome.check(address) == address)
    let shell = MediaShell(address: address)
    let mediaID = try #require(env["MYMEDIA_ITEM"])
    var clip = try #require(try await client.clips([mediaID]).first)
    clip.fields = [
      .with {
        $0.key = "original"
        $0.value = "Orbit"
      },
      .with {
        $0.key = "summary"
        $0.value = "飞船在深空中进入轨道。"
      },
      .with {
        $0.key = "episodeSummary"
        $0.value = "第一集"
      },
      .with {
        $0.key = "actors"
        $0.value = "何星"
      },
      .with {
        $0.key = "date"
        $0.value = "2026-12-14"
      },
    ]
    clip.title = "轨道"
    try await render(shell, snapshot: env["MYMEDIA_HOME_PROOF"])
    for section in [
      MediaRoute.library, .favorites, .history, .search, .downloads, .settings,
      .collection(clip.libraryID), .playlist("missing"),
    ] {
      try await render(shell.section(section))
    }
    try await render(
      NavigationStack { ClipDetail(client: client, library: clip.libraryID, clip: clip) })
    try await render(
      HomeCards(row: HomeRow(.continuing), store: ShelfStore.shared(client), items: [clip]))
    clip.title = "比夜空更远的星球与第一百零一次旅行"
    clip.thumbnail = ""
    try await render(
      FeatureBanner(store: ShelfStore.shared(client), items: [clip]).environment(
        \.dynamicTypeSize, .accessibility3
      ).environment(\.colorScheme, .light))
    clip.thumbnail = "/images/posters/sample.webp"
    try await render(FeatureBanner(store: ShelfStore.shared(client), items: [clip]))
  }
#endif
