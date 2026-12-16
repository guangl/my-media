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
  item.episode = "4"
  let arrival = HomeTile(item: item, client: client, resume: false, arrival: true)
  #expect(arrival.caption == "更新至第 4 集")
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
  let library = UUID().uuidString
  let url = try #require(clip.management(client, library: library))
  #expect(url.path == "/media/catalog")
  #expect(url.query == "library=" + library + "&item=" + clip.id)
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

@Test func libraryRoutesUseTheirOwnSearchField() {
  #expect(MediaRoute.library.hasSearchField)
  #expect(MediaRoute.collection("电影").hasSearchField)
  #expect(MediaRoute.search.hasSearchField)
  #expect(!MediaRoute.bookmarks.hasSearchField)
  #expect(!MediaRoute.home.hasSearchField)
  #expect(!MediaRoute.smart(library: "电影", name: "高分").hasSearchField)
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_UI_PREVIEW_URL"] != nil))
  @MainActor func previewLibraryNavigation() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_UI_PREVIEW_URL"])
    let client = PlaybackClient(address: address)
    let id = try #require(env["MYMEDIA_UI_PREVIEW_ITEM"])
    let clip = try #require(try await client.clips([id]).first)
    let shell = MediaShell(address: address)
    try await render(
      shell.environment(\.scenePhase, .active).environment(\.colorScheme, .dark),
      snapshot: env["MYMEDIA_HOME_PROOF"])
    try await render(
      NavigationStack { ClipDetail(client: client, library: clip.libraryID, clip: clip) }
        .environment(\.colorScheme, .dark).tint(Cinema.accent),
      snapshot: env["MYMEDIA_DETAIL_PROOF"])
    try await render(shell.section(.bookmarks))
    try await render(shell.section(.personal).frame(width: 390))
    let personal = PersonalLibrary(client: client)
    let panels = PersonalLibrary.Panel.allCases
    #expect(Set(panels.map(\.id)).count == panels.count)
    for panel in panels {
      try await render(personal.destination(panel).frame(width: 390))
    }
    let episodes = try await EpisodeSection.load(
      client: client, library: clip.libraryID, clip: clip)
    try await render(
      QuickEpisodes(client: client, episodes: episodes.rows, current: clip, playing: false) { _ in }
        .environment(\.colorScheme, .dark).tint(Cinema.accent).background(Cinema.background),
      snapshot: env["MYMEDIA_QUICK_PROOF"])
    try await render(
      ViewingSettings(client: client).environment(\.colorScheme, .dark).tint(Cinema.accent),
      snapshot: env["MYMEDIA_SETTINGS_PROOF"])
  }
#endif

@Test func homeRoutesDistinguishExactEpisodesAndResuming() {
  var clip = Clip()
  clip.reason = "等待入库"
  #expect(clip.shelfPlayTitle == "等待入库")
  #expect(!HomeRow(.next).startsPlayback(clip))
  clip.playable = true
  #expect(HomeRow(.next).startsPlayback(clip))
  #expect(HomeRow(.continuing).startsPlayback(clip))
  #expect(!HomeRow(.today).startsPlayback(clip))
  #expect(HomeRow(.recent).exactEpisode)
  #expect(!HomeRow(.favorites).exactEpisode)
  var data = ShelfData()
  data.continuing = ["a", "b", "c"]
  clip.id = "a"
  clip.progress.session = "shared"
  var copy = clip
  copy.id = "b"
  var other = clip
  other.id = "c"
  other.progress.session = "another"
  let clips = ["a": clip, "b": copy, "c": other]
  let row = HomeRow(.continuing)
  #expect(row.visible(data, clips: clips, excluding: "a") == [other])
  #expect(row.visible(data, clips: clips, excluding: "") == [clip, copy, other])
}

@Test @MainActor func castStripLabelsUseVerifiedRoles() async throws {
  var item = Clip()
  item.provider = "tmdb"
  item.fields = [
    .with {
      $0.key = "actors"
      $0.value = "陈舟"
    },
    .with {
      $0.key = "characters"
      $0.value = "林遥"
    },
    .with {
      $0.key = "_credits"
      $0.value = #"[{"id":"42","name":"陈舟","role":"actors","character":"林遥"}]"#
    },
  ]
  let person = try #require(Favorite.people(item).first)
  #expect(person.castInitial == "陈")
  #expect(person.castRole(item) == "饰 林遥")
  #if os(macOS)
    let store = ShelfStore(client: PlaybackClient(address: "file:///cast-fixture"))
    try await render(NavigationStack { CastStrip(store: store, item: item) })
  #endif
  item.locked = ["characters"]
  #expect(person.castRole(item) == "演员")
}

#if os(macOS)
  @Test @MainActor func playbackSettingsRenderWithoutAConnectedServer() async throws {
    let name = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: name))
    defer { storage.removePersistentDomain(forName: name) }
    let client = PlaybackClient(address: "file:///offline-" + name)
    let theme = ThemeStore(client.address, storage: storage)
    for page in ViewingPage.allCases {
      try await render(
        ViewingSettings(client: client, page: page)
          .environment(\.themeStore, theme)
          .defaultAppStorage(storage))
    }
    var clip = Clip()
    clip.id = name
    let preferences = TrackPreferences(clip, server: client.address, defaults: storage)
    let scope = try #require(preferences.scope)
    storage.set("no", forKey: "track.sid." + scope)
    try await render(WorkPlaybackSettings(scope: scope, preferences: preferences))
    #expect(storage.string(forKey: "track.sid." + scope) == "no")
    #expect(storage.object(forKey: "rate." + scope) == nil)
  }
#endif

@Test @MainActor func phoneWelcomeChecksTheAddressBeforeEnteringTheLibrary() async throws {
  let connection = WelcomeConnection()
  let input = WelcomeConnection.phoneAddress(" 192.168.1.10:8787/ ")
  let result = await connection.check(input) { endpoint in
    #expect(endpoint == "http://192.168.1.10:8787")
    return ServiceStatus(.with {
      $0.initialized = true
      $0.database = "connected"
    })
  }
  #expect(result == "http://192.168.1.10:8787")
  #expect(WelcomeConnection.phoneAddress("https://nas.local") == "https://nas.local")
  #expect(await connection.check(WelcomeConnection.phoneAddress("file:///tmp")) == nil)
}
