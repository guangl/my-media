import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit
@testable import MyMediaUI

#if os(macOS)
  import AppKit
#endif

@Test @MainActor func previewsRespectServerFiltersExpiryAndFreshPagination() throws {
  let home = HomePreview(libraries: [], counts: nil, clips: [:])
  #expect(home.valid())
  #expect(!home.valid(at: home.created + .seconds(120)))
  let cache = CatalogPreviewStore()
  let start = ContinuousClock.now
  let query = CatalogQuery(library: "a", search: "", filter: "")
  var page = Mymedia_V1_CatalogResponse()
  page.items = [.with { $0.id = "one" }]
  page.next = "old-cursor"
  cache.save(page, endpoint: "local", query: query, now: start)
  #expect(cache.read(endpoint: "other", query: query) == nil)
  let preview = try #require(cache.read(endpoint: "local", query: query))
  #expect(preview.next.isEmpty && preview.items == page.items)
  var changed = query
  changed.rules.order = "random"
  cache.save(page, endpoint: "local", query: changed)
  #expect(cache.read(endpoint: "local", query: changed) == nil)
  #expect(cache.read(endpoint: "local", query: query, now: start + .seconds(45)) == nil)
  for index in 0...6 {
    cache.save(page, endpoint: String(index), query: query, now: start + .seconds(index))
  }
  #expect(cache.read(endpoint: "0", query: query) == nil)
  cache.save(.init(), endpoint: "6", query: query)
  #expect(cache.read(endpoint: "6", query: query) == nil)
}

#if os(macOS)
  @Test @MainActor func artworkDecodesWithinBudgetAndKeepsVariantsSeparate() throws {
    let source = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: 512, pixelsHigh: 256,
      bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
      colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
    let data = try #require(source?.representation(using: .png, properties: [:]))
    let result = try ArtworkRequest.decode(data, pixels: 128)
    #expect(result.width == 128 && result.height == 64)
    #expect(throws: URLError.self) { try ArtworkRequest.decode(Data(), pixels: 128) }
    let url = URL(filePath: "/art")
    #expect(ArtworkRequest(url: url, pixels: 128).key != ArtworkRequest(url: url, pixels: 256).key)
  }

  @Test @MainActor func concurrentReadersShareDecodedArtwork() async throws {
    let url = URL(filePath: "/cover")
    let request = ArtworkRequest(url: url, pixels: 64)
    let store = ArtworkStore { _ in
      try await Task.sleep(for: .milliseconds(5))
      let context = try #require(
        CGContext(
          data: nil, width: 64, height: 64, bitsPerComponent: 8,
          bytesPerRow: 256, space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
      return try #require(context.makeImage())
    }
    async let first = store.load(request)
    async let second = store.load(request)
    let images = try await (first, second)
    #expect(images.0 === images.1)
    #expect(store.cached(request) === images.0)
    #expect(store.cached(ArtworkRequest(url: url, pixels: 128)) == nil)
  }

  @Test @MainActor func measureMediaNavigationAndWarmLibraryLayout() throws {
    let query = CatalogQuery(library: "bench", search: "", filter: "")
    let cache = CatalogPreviewStore()
    var page = Mymedia_V1_CatalogResponse()
    page.items = (0..<50).map { number in
      Clip.with {
        $0.id = String(number)
        $0.workKey = String(number)
        $0.title = "影片 \(number)"
      }
    }
    cache.save(page, endpoint: "bench", query: query)
    func scene(_ selected: Bool) -> some View {
      VStack {
        MediaNavigationLabel("动画电影", icon: "film", selected: selected, tint: .teal)
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 144))]) {
          ForEach(page.items.prefix(12), id: \.id) { clip in
            ArtworkFrame(aspect: 2 / 3, radius: 12) {
              Text(clip.title)
            }.overlay(alignment: .topTrailing) { MediaBadge("未看") }
          }
        }
      }.frame(width: 1000, height: 640)
    }
    let host = NSHostingView(rootView: scene(false))
    host.frame = NSRect(x: 0, y: 0, width: 1000, height: 640)
    let window = NSWindow(
      contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    var samples: [Double] = []
    for index in 0..<100 {
      let start = ContinuousClock.now
      guard let snapshot = cache.read(endpoint: "bench", query: query) else {
        throw URLError(.resourceUnavailable)
      }
      let items = query.wallItems(snapshot.items, kind: "anime")
      host.rootView = scene(index.isMultiple(of: 2))
      host.layoutSubtreeIfNeeded()
      let elapsed = start.duration(to: .now).components
      samples.append(Double(elapsed.seconds) * 1000 + Double(elapsed.attoseconds) / 1e15)
      #expect(items.count == 50)
    }
    samples.sort()
    print(
      "Warm layout ms p50=\(samples[49]) p95=\(samples[94]) max=\(samples[99])"
        + " over15=\(samples.filter { $0 > 15 }.count)"
    )
  }
#endif

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_UI_PROBE"] != nil))
  @MainActor func measureCatalogAndPosterReuse() async throws {
    let env = ProcessInfo.processInfo.environment
    let address = try #require(env["MYMEDIA_UI_PROBE"])
    let client = PlaybackClient(address: address)
    let request = CatalogQuery(
      library: "", search: try #require(env["MYMEDIA_UI_QUERY"]),
      filter: "", allLibraries: true
    ).request(after: "")
    var items: [Clip] = []
    for _ in 0..<6 {
      let start = ContinuousClock.now
      let response = try await StatusClient.client(address).catalog(request: request).result.get()
      print("Catalog RPC", start.duration(to: .now), response.items.count)
      items = response.items
    }
    let clip = try #require(items.first { $0.hasPoster })
    let endpoint = try #require(URL(string: address))
    let poster = ArtworkRequest(
      url: endpoint.appending(path: clip.artwork(width: 480)), pixels: 720)
    let start = ContinuousClock.now
    let image = try await ArtworkStore.shared.load(poster)
    print("Poster fetch and decode", start.duration(to: .now))
    let warm = ContinuousClock.now
    let reused = try await ArtworkStore.shared.load(poster)
    print("Decoded poster reuse", warm.duration(to: .now))
    #expect(image === reused)
    guard let path = env["MYMEDIA_UI_OUTPUT"] else { return }
    try await captureArtwork(client: client, items: items, path: path)
  }

  @MainActor private func captureArtwork(client: PlaybackClient, items: [Clip], path: String)
    async throws
  {
    if let url = items.first?.backdrop(client) {
      _ = try? await ArtworkStore.shared.load(ArtworkRequest(url: url, pixels: 1920))
    }
    for item in items.prefix(3) {
      if let url = item.detailImage(item.detail("still"), client: client) {
        _ = try? await ArtworkStore.shared.load(ArtworkRequest(url: url, pixels: 640))
      }
    }
    for scheme in [ColorScheme.light, .dark] {
      let store = ShelfStore(client: client)
      let screen = NavigationStack {
        ScrollView {
          VStack(alignment: .leading, spacing: 22) {
            FeatureBanner(store: store, items: Array(items.prefix(4)))
            VStack(alignment: .leading, spacing: 12) {
              MediaHeading("继续观看")
              HStack(spacing: 16) {
                ForEach(items.prefix(3), id: \.id) { item in
                  HomeTile(item: item, client: client, resume: true)
                }
              }
            }.padding(.horizontal, Cinema.inset)
          }
        }.background(Cinema.surface(scheme))
      }.environment(\.colorScheme, scheme)
      try await render(screen, snapshot: path + "/\(scheme).png")
    }
  }
#endif

@Test @MainActor func captionRateInputPreservesPrecisionAndRejectsInvalidDrafts() {
  #expect(CaptionRateField.parse("1,042") == 1.042)
  #expect(CaptionRateField.parse("0.95998") == 0.96)
  #expect(CaptionRateField.parse("3") == 2)
  #expect(CaptionRateField.parse("0.1") == 0.5)
  #expect(CaptionRateField.parse("") == nil)
  #expect(CaptionRateField.parse("nan") == nil)
}

#if os(macOS)
  @Test @MainActor func returnControlAcceptsFirstClickAcrossItsLabel() throws {
    var presses = 0
    let host = NSHostingView(
      rootView: MediaReturnButton { presses += 1 }.frame(width: 84, height: 40))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 84, height: 40),
      styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    let control = try #require(host.hitTest(NSPoint(x: 42, y: 20)) as? MediaReturnButton.Control)
    #expect(control.acceptsFirstMouse(for: nil))
    #expect(!control.mouseDownCanMoveWindow)
    #expect(host.hitTest(NSPoint(x: 18, y: 20)) === control)
    #expect(host.hitTest(NSPoint(x: 65, y: 20)) === control)
    control.performClick(nil)
    #expect(presses == 1)
  }
#endif
