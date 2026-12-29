import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
#endif

@Test @MainActor func shelfPlaybackKeepsTappedEpisodeUntilDismissal() {
  let playback = ShelfPlayback()
  var clip = Clip()
  clip.id = "first"
  playback.present(clip)
  #expect(playback.selection == nil)
  clip.playable = true
  playback.present(clip)
  clip.id = "next"
  playback.present(clip)
  #expect(playback.selection?.clip.id == "first")
  playback.selection = nil
  playback.present(clip)
  #expect(playback.selection?.clip.id == "next")
}

@Test(arguments: [HomeSection.continuing, .next])
@MainActor func shelfRefreshDuringCreditsKeepsPlayingWhenTheLaunchingRowDisappears(
  section: HomeSection
) throws {
  var episode = Clip()
  episode.id = "second"
  episode.episode = "2"
  episode.season = "1"
  episode.playable = true
  episode.progress.duration = 1421.02
  episode.progress.position = 5
  var data = ShelfData()
  data.continuing = [episode.id]
  data.nextUp = [episode.id]
  let row = HomeRow(section)
  let playback = ShelfPlayback()
  let item = try #require(row.visible(data, clips: [episode.id: episode]).first)
  try #require(row.startsPlayback(item))
  playback.present(item)
  episode.progress.position = 1340.87
  episode.progress.watched = true
  data.continuing = []
  data.nextUp = []
  #expect(row.visible(data, clips: [:]).isEmpty)
  let selected = try #require(playback.selection?.clip)
  #expect(selected.id == episode.id)
  var next = episode
  next.id = "third"
  next.episode = "3"
  let screen = PlayerScreen(
    client: PlaybackClient(address: "file:///test"), clip: selected,
    episodes: [episode, next], mode: "auto")
  #expect(screen.completionAction(mode: "next") == .next(next))
}

@Test @MainActor func recentSeasonUsesGuideAndAvailableEpisodes() {
  var item = Clip()
  item.episode = "12"
  item.season = "1"
  var tile = HomeTile(
    item: item, client: PlaybackClient(address: "http://127.0.0.1:1"), resume: false,
    arrival: true, seasonInfo: .with { $0.available = 12 })
  #expect(tile.caption == "第 1 季 · 第 12 集")
  tile.seasonInfo?.total = 12
  #expect(tile.caption == "第 1 季 · 全 12 集")
  tile.seasonInfo?.available = 11
  #expect(tile.caption == "第 1 季 · 第 12 集")
  tile.seasonInfo?.available = 1
  #expect(tile.caption == "第 1 季 · 第 12 集")
  tile.seasonInfo?.available = 12
  tile.seasonInfo?.total = 24
  #expect(tile.caption == "第 1 季 · 更新至第 12 集")
  item.season = "2"
  let second = HomeTile(
    item: item, client: tile.client, resume: false, arrival: true,
    seasonInfo: .with {
      $0.available = 12
      $0.total = 12
    })
  #expect(second.caption == "第 2 季 · 全 12 集")
}

@Test(arguments: [CGFloat(194), 254, 320])
@MainActor func continuingCardsReserveTwoTitleLinesAndKeepTheirCoverHeight(width: CGFloat) throws {
  let client = PlaybackClient(address: "file:///test")
  func height(_ title: String, proposedHeight: CGFloat? = nil) throws -> Int {
    var item = Clip()
    item.title = title
    item.playable = true
    item.progress.position = 30
    item.progress.duration = 600
    let renderer = ImageRenderer(content: HomeTile(item: item, client: client, resume: true))
    renderer.proposedSize = ProposedViewSize(width: width, height: proposedHeight)
    return try #require(renderer.cgImage).height
  }
  let short = try height("深海")
  let long = String(repeating: "海洋探险纪录片", count: 8)
  #expect(try height(long) == short)
  #expect(try height(long, proposedHeight: CGFloat(short) - 16) == short)
}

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
  #expect(item.backdrop(client)?.path == "/media/images/tmdb/w1280/example.jpg")
  let high = try #require(item.backdrop(client))
  let original = try #require(item.availableBackdrop(client, failed: [high]))
  #expect(original.path == "/media/images/tmdb/w500/example.jpg")
  #expect(item.availableBackdrop(client, failed: [high, original]) == nil)
  item.progress.position = 3
  item.progress.duration = 124
  let card = HomeTile(item: item, client: client, resume: true)
  #expect(card.caption == "剩余 3 分钟")
  #expect(HomeTile(item: item, client: client, resume: false).caption == "2026")
  item.episode = "4"
  item.season = "2"
  let arrival = HomeTile(item: item, client: client, resume: false, arrival: true)
  #expect(arrival.caption == "第 4 集")
  var work = HomeTile(item: item, client: client, resume: false, libraryWork: true)
  #expect(work.caption == "2026")
  work.summary = WorkSummary(
    seasons: 2, episodes: 23, specials: 2, watched: 4, missing: 1, upcoming: nil,
    fresh: false, versions: 1)
  #expect(work.caption == "2026 · 2 季 · 23 集")
}

#if os(macOS)
  @Test @MainActor func welcomeValidatesBeforeStoringAddress() async {
    let state = WelcomeConnection()
    let url = "http://127.0.0.1:8787/server/"
    #expect(await state.check("bad host") == nil)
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
      MediaRoute.library, .favorites, .search, .downloads, .settings,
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

@Test @MainActor func appearanceSyncIsOptInAndSurvivesConflicts() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let mac = ThemeStore("nas", storage: storage)
  await mac.sync { _ in
    Issue.record("未启用同步时访问了服务器")
    return ThemeRevision()
  }
  var local = mac.settings
  local.radius = 18
  local.tint = [0, 0.5, 1]
  local.layout = "详情"
  local.sidebar.reverse()
  local.hidden.insert(.favorites)
  mac.save(local, enabled: true)
  await mac.sync { _ in throw URLError(.networkConnectionLost) }
  let restored = ThemeStore("nas", storage: storage)
  #expect(restored.enabled && restored.settings == local)
  #expect(!ThemeStore("different", storage: storage).enabled)
  var shared = ThemeRevision()
  await restored.sync { request in
    if let request {
      #expect(request.revision == 0)
      shared = ThemeRevision(revision: 1, settings: request.settings)
    }
    return shared
  }
  #expect(shared.settings == local)
  var phone = local
  phone.layout = "列表"
  shared = ThemeRevision(revision: 2, settings: phone)
  local.motion = false
  restored.save(local, enabled: true)
  await restored.sync { _ in shared }
  #expect(restored.remote == shared && restored.settings == local)
  restored.resolve(useLocal: true)
  await restored.sync { request in
    if let request {
      #expect(request.revision == 2)
      shared = ThemeRevision(revision: 3, settings: request.settings)
    }
    return shared
  }
  #expect(shared.settings == local)
  shared = ThemeRevision(revision: 4, settings: phone)
  await restored.sync { _ in shared }
  #expect(restored.settings == phone)
  #if os(macOS)
    try await render(ThemeEditor(store: restored))
  #endif
}

@Test func rejectsInvalidAppearance() {
  var phone = AppearanceSettings()
  phone.radius = -1
  #expect(!phone.valid)
  #expect(AppearanceSettings.posterColor(Data()) == nil)
}

@Test func detailLinksAndSimilarTitlesRespectWorkBoundaries() throws {
  let client = PlaybackClient(address: "http://127.0.0.1:1/media")
  var clip = Clip()
  clip.id = UUID().uuidString
  clip.series = "同系列"
  clip.title = "开篇"
  clip.playable = true
  #expect(clip.detailImage("https://image.tmdb.org.bad/t/p/w500/a", client: client) == nil)
  var next = clip
  next.id = "next"
  next.title = "续集"
  var other = next
  other.id = "other"
  other.series = "另外一部"
  #expect(Clip.relatedWorks([clip, next, other, other], excluding: clip).map(\.id) == ["other"])
}

@Test func homeBannerReflectsRealProgressAndQuality() {
  var clip = Clip()
  clip.playable = true
  clip.episode = "4"
  clip.technical = "HEVC · 3840 × 2160 · HDR10"
  #expect(clip.shelfQuality == "4K HDR")
  #expect(clip.shelfPlayTitle == "播放 第 4 集")
  clip.progress.position = 1102
  #expect(clip.shelfPlayTitle == "继续播放 第 4 集 · 18:22")
  clip.progress.position = 3719
  #expect(clip.shelfTime == "01:01:59")
  clip.progress.watched = true
  #expect(clip.shelfTime.isEmpty)
  clip.episode = ""
  clip.technical = "HEVC · 3840.0 秒"
  #expect(clip.shelfPlayTitle == "播放")
  #expect(clip.shelfQuality.isEmpty)
}

@Test func expandedShelfHonorsAvailabilityOrderAndDismissals() {
  var data = ShelfData()
  data.recent = ["b", "missing", "unavailable", "a"]
  let first = Clip.with {
    $0.id = "b"
    $0.playable = true
  }
  let last = Clip.with {
    $0.id = "a"
    $0.playable = true
  }
  let unavailable = Clip.with { $0.id = "unavailable" }
  let clips = ["b": first, "a": last, "unavailable": unavailable]
  var row = HomeRow(.recent)
  row.limit = 1
  #expect(row.visible(data, clips: clips) == [first])
  #expect(row.visible(data, clips: clips, expanded: true) == [first, unavailable, last])
  data.recent.removeFirst()
  #expect(row.visible(data, clips: clips, expanded: true) == [unavailable, last])
}

@Test func settingsSearchMatchesOnlyRelevantCategories() {
  #expect(ViewingPage.allCases.filter { $0.matches("  主题 ") } == [.theme])
  #expect(ViewingPage.allCases.allSatisfy { $0.matches(" ") })
  #expect(!ViewingPage.allCases.contains { $0.matches("不存在") })
}

@Test func libraryRoutesUseTheirOwnSearchField() {
  #expect(MediaRoute.library.hasSearchField)
  #expect(MediaRoute.collection("电影").hasSearchField)
  #expect(MediaRoute.search.hasSearchField)
  #expect(!MediaRoute.home.hasSearchField)
  #expect(!MediaRoute.smart(library: "电影", name: "高分").hasSearchField)
}

@Test func privateTitlesKeepTheCatalogNumberAndLocalizedNameDistinct() {
  var item = Clip()
  item.provider = "av"
  item.series = "ABC-123"
  item.title = "中文片名"
  #expect(item.privateWorkTitle == "中文片名")
  item.title = item.series
  #expect(item.privateWorkTitle == nil)
}
