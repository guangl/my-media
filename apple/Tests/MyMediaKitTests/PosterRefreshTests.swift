#if os(macOS)
  import AppKit
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_POSTER_SIGNAL"] != nil))
  @MainActor func posterReplacementAndSmartList() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_PLAYBACK_URL"])
    let library = try #require(env["MYMEDIA_LIBRARY"])
    let signal = try #require(env["MYMEDIA_POSTER_SIGNAL"])
    let client = PlaybackClient(address: address)
    let saved = try savedRules(address: address, library: library)
    var query = CatalogQuery(library: library, search: "", filter: "", rules: saved)
    func fetch() async throws -> [Clip] {
      try await StatusClient.client(address).catalog(request: query.request(after: "")).result.get()
        .items
    }
    query.rules["resolution"] = "4k"
    let excluded = try await fetch()
    #expect(excluded.isEmpty)
    query.rules = saved
    let initial = try await fetch()
    let old = try #require(initial.first)
    #expect(initial.count == 1)
    let host = NSHostingView(rootView: Thumbnail(client: client, clip: old))
    host.frame = NSRect(x: 0, y: 0, width: 160, height: 240)
    let window = NSWindow(
      contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    defer {
      window.contentView = nil
    }

    try await verifyColor(host, red: true)
    try Data().write(to: URL(fileURLWithPath: signal))
    var replacement: Clip?
    let deadline = ContinuousClock.now + .seconds(30)
    await refreshSmartList(every: .milliseconds(300)) {
      if ContinuousClock.now > deadline { throw CancellationError() }
      let clips = try await fetch()
      guard clips.count == 2, clips.last?.episode == "2",
        let first = clips.first, first.id == old.id, first.thumbnail != old.thumbnail
      else { return }
      replacement = first
      throw CancellationError()
    }
    host.rootView = Thumbnail(client: client, clip: try #require(replacement))
    try await verifyColor(host, red: false)
  }
  @MainActor private func verifyColor(_ host: NSHostingView<Thumbnail>, red: Bool) async throws {
    for _ in 0..<50 {
      try await Task.sleep(for: .milliseconds(100))
      host.layoutSubtreeIfNeeded()
      let image = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
      host.cacheDisplay(in: host.bounds, to: image)
      let color = try #require(
        image.colorAt(x: image.pixelsWide / 2, y: image.pixelsHigh / 2)?.usingColorSpace(.sRGB))
      // Image conversion and color management can mix channels. Check dominance.
      let dominant = red ? color.redComponent : color.greenComponent
      let other = red ? color.greenComponent : color.redComponent
      if dominant > max(other, color.blueComponent) + 0.2 {
        print("Poster RGB", color.redComponent, color.greenComponent, color.blueComponent)
        return
      }
    }
    Issue.record("Thumbnail did not render the expected poster")
  }

  @MainActor private func savedRules(address: String, library: String) throws -> CatalogRules {
    let key = LibraryLists.key(address, library)
    let devices = [UUID().uuidString, UUID().uuidString]
    let mac = try #require(UserDefaults(suiteName: devices[0]))
    let phone = try #require(UserDefaults(suiteName: devices[1]))
    defer {
      mac.removePersistentDomain(forName: devices[0])
      phone.removePersistentDomain(forName: devices[1])
    }
    let layoutKey = "MyMedia.home." + address
    var custom = HomeRow(.following)
    custom.grid = true
    mac.set(try JSONEncoder().encode([custom]), forKey: layoutKey)
    #expect(HomeRow.restore(mac.data(forKey: layoutKey) ?? Data()).first == custom)
    #expect(HomeRow.restore(phone.data(forKey: layoutKey) ?? Data()) == HomeRow.standard)
    let rules = CatalogRules(values: ["resolution": "sd", "provider": "local"], order: "path_asc")
    LibraryLists(current: rules, saved: ["本地": rules]).write(key, to: mac)
    let saved = try #require(LibraryLists.read(key, from: mac).saved["本地"])
    return saved
  }
#endif
