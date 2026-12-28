import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

private func compressedWallpaper() throws -> Data {
  let path = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".png")
  defer { try? FileManager.default.removeItem(at: path) }
  try Data("not an image".utf8).write(to: path)
  #expect(throws: URLError.self) { try AppearanceSettings.compress(path) }
  let pixel = try #require(
    Data(
      base64Encoded:
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    ))
  try pixel.write(to: path)
  return try AppearanceSettings.compress(path)
}

@Test @MainActor func customAppearanceRendersAndRejectsDamagedPreferences() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  storage.set(false, forKey: "catalogGrid")
  storage.set("浅色", forKey: "cinemaAppearance")
  let store = ThemeStore("offline", storage: storage)
  #expect(store.settings.appearance == .light && store.settings.layout == "列表")
  var theme = store.settings
  theme.wallpaper = try compressedWallpaper()
  let image = try #require(theme.wallpaper)
  #expect(image.starts(with: [0xff, 0xd8]))
  let accent = try #require(AppearanceSettings.posterColor(image))
  #expect(accent.count == 3)
  #expect(accent.allSatisfy { (0...1).contains($0) })
  theme.font = "等宽"
  theme.size = 21
  theme.tint = [0.2, 0.1, 0.7]
  theme.motion = false
  theme.posterTint = true
  theme.hidden.insert(.downloads)
  #expect(theme.bodyFont != .body && theme.accent != nil)
  #expect(Set(theme.sidebar.map(\.route)).count == 4)
  #expect(Set(theme.sidebar.map(\.symbol)).count == 4)
  store.save(theme, enabled: true)
  var invalid = theme
  #expect(theme.activeSidebar == [.favorites, .downloads])
  invalid.sidebar.append(.history)
  store.save(invalid, enabled: false)
  #expect(store.settings == theme && store.enabled)
  await store.sync { _ in ThemeRevision(revision: 3, settings: invalid) }
  #expect(store.remote == nil && store.status.contains("未完成"))
  await store.sync { _ in ThemeRevision(revision: 3, settings: AppearanceSettings()) }
  #expect(store.remote?.revision == 3)
  #if os(macOS)
    try await render(ThemeEditor(store: store).environment(\.cinemaStyle, theme))
    try await render(Wallpaper().environment(\.cinemaStyle, theme))
  #endif
  store.resolve(useLocal: false)
  #expect(store.settings == AppearanceSettings() && store.remote == nil)
  store.save(theme, enabled: false)
  #expect(!ThemeStore("offline", storage: storage).enabled)
}

@Test @MainActor func appearanceIgnoresLateResponsesAfterOptOut() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  let store = ThemeStore("offline", storage: storage)
  let initial = AppearanceSettings()
  var local = initial
  local.radius = 30
  store.save(initial, enabled: true)
  await store.sync { request in
    if request == nil { return ThemeRevision() }
    store.save(local, enabled: false)
    return ThemeRevision(revision: 1, settings: initial)
  }
  #expect(store.settings == local && !store.enabled)
  store.save(local, enabled: true)
  await store.sync { _ in
    store.save(initial, enabled: false)
    return ThemeRevision(revision: 1, settings: local)
  }
  #expect(store.settings == initial && !store.enabled)
  store.save(initial, enabled: true)
  await store.sync { request in
    if request == nil { return ThemeRevision() }
    return ThemeRevision(revision: -1, settings: nil)
  }
  #expect(store.status.contains("未完成"))
}

#if os(macOS)
  @Test(
    .enabled(
      if: ProcessInfo.processInfo.environment["MYMEDIA_APPLE_COVERAGE"] != nil
        || ProcessInfo.processInfo.environment["MYMEDIA_POSTER_SIGNAL"] != nil))
  @MainActor func appearanceAndDiscoveryAgainstPlaybackFixture() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let id = try #require(env["MYMEDIA_ITEM"])
    let client = PlaybackClient(address: address)
    let clip = try #require(try await client.clips([id]).first)
    let name = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: name))
    defer { storage.removePersistentDomain(forName: name) }
    let store = ThemeStore(address, storage: storage)
    var theme = AppearanceSettings()
    theme.wallpaper = try compressedWallpaper()
    theme.posterTint = true
    theme.layout = "详情"
    theme.motion = false
    theme.font = "圆体"
    store.save(theme, enabled: true)
    await store.sync()
    #expect(store.status.contains("已同步"))
    let other = ThemeStore(address + "/", storage: storage)
    other.save(AppearanceSettings(), enabled: true)
    await other.sync()
    #expect(other.remote?.settings == theme)
    other.resolve(useLocal: false)
    #expect(other.settings == theme)
    let ids = try await WatchOrderClient.fetch(client.address, item: id).map(\.id)
    #expect(ids.contains(id))
    let report = try await WorkSummary.read(client, library: clip.libraryID, ids: [id])
    #expect((report[id]?.versions ?? 0) >= 1)
    try await render(NavigationStack { WatchOrder(client: client, clip: clip) })
    let query = CatalogQuery(library: clip.libraryID, search: "", filter: "")
    try await render(
      CatalogBrowser(client: client, kind: clip.libraryKind, query: query)
        .environment(\.cinemaStyle, theme).environment(\.themeStore, store))
    try await render(
      NavigationStack {
        ClipDetail(client: client, library: clip.libraryID, clip: clip)
      }.environment(\.cinemaStyle, theme))
  }
#endif

@Test func posterSizeSharesThemeButAllowsLibraryOverride() throws {
  var theme = AppearanceSettings()
  let legacy = try JSONEncoder().encode(theme)
  #expect(try JSONDecoder().decode(AppearanceSettings.self, from: legacy).posterWidth == nil)
  theme.posterWidth = 220
  let restored = try JSONDecoder().decode(
    AppearanceSettings.self, from: JSONEncoder().encode(theme))
  var layout = PosterLayout()
  #expect(layout.preferredWidth(restored.posterWidth) == 220)
  layout.width = 100
  #expect(layout.preferredWidth(restored.posterWidth) == 100)
  theme.posterWidth = 10000
  #expect(!theme.valid)
}
