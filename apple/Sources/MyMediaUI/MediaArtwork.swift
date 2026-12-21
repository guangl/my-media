import Foundation
import ImageIO
import SwiftUI

struct ArtworkRequest: Hashable, Sendable {
  let url: URL
  let pixels: Int
  var key: NSString { "\(pixels):\(url.absoluteString)" as NSString }

  static func decode(_ data: Data, pixels: Int) throws -> CGImage {
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true,
      kCGImageSourceThumbnailMaxPixelSize: pixels,
      kCGImageSourceShouldCacheImmediately: true,
    ]
    guard let source = CGImageSourceCreateWithData(data as CFData, nil),
      let result = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    else { throw URLError(.cannotDecodeContentData) }
    return result
  }

  // TMDB uses immutable image paths. Keep local artwork on its existing refresh schedule.
  var isTMDBImage: Bool {
    url.scheme == "https" && url.host == "image.tmdb.org" && url.path.hasPrefix("/t/p/")
  }

  private static let artworkSession: URLSession = {
    let config = URLSessionConfiguration.default
    config.urlCache = URLCache(
      memoryCapacity: 8 << 20, diskCapacity: 128 << 20,
      directory:
        URL.cachesDirectory.appending(path: "MyMediaArtwork"))
    return URLSession(configuration: config)
  }()

  func fetch() async throws -> CGImage {
    let session = isTMDBImage ? Self.artworkSession : URLSession.shared
    let (data, response) = try await session.data(from: url)
    guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    try Task.checkCancellation()
    return try Self.decode(data, pixels: pixels)
  }
}

@MainActor
final class ArtworkStore {
  static let shared = ArtworkStore()
  private final class Entry {
    let image: CGImage
    let created = ContinuousClock.now
    init(_ image: CGImage) { self.image = image }
  }
  private let cache = NSCache<NSString, Entry>()
  private struct Flight {
    let task: Task<CGImage, Error>
    var readers = Set<UUID>()
  }
  private var pending: [ArtworkRequest: Flight] = [:]
  private let fetch: @Sendable (ArtworkRequest) async throws -> CGImage

  init(
    fetch: @escaping @Sendable (ArtworkRequest) async throws -> CGImage = { try await $0.fetch() }
  ) {
    self.fetch = fetch
    cache.totalCostLimit = 96 << 20
    cache.countLimit = 180
  }

  func cached(_ request: ArtworkRequest) -> CGImage? {
    guard let entry = cache.object(forKey: request.key),
      request.isTMDBImage || entry.created.duration(to: .now) < .seconds(60)
    else { return nil }
    return entry.image
  }

  func load(_ request: ArtworkRequest) async throws -> CGImage {
    if let hit = cached(request) { return hit }
    try Task.checkCancellation()
    let reader = UUID()
    if pending[request] == nil {
      pending[request] = Flight(task: Task { try await fetch(request) })
    }
    pending[request]?.readers.insert(reader)
    guard let task = pending[request]?.task else { throw CancellationError() }
    defer { release(request, reader) }
    return try await withTaskCancellationHandler {
      let image = try await task.value
      try Task.checkCancellation()
      cache.setObject(Entry(image), forKey: request.key, cost: image.bytesPerRow * image.height)
      return image
    } onCancel: {
      Task { @MainActor in self.release(request, reader) }
    }
  }

  private func release(_ request: ArtworkRequest, _ reader: UUID) {
    guard pending[request]?.readers.remove(reader) != nil,
      pending[request]?.readers.isEmpty == true
    else { return }
    pending.removeValue(forKey: request)?.task.cancel()
  }
}

public struct MediaArtwork<Content: View>: View {
  private let request: ArtworkRequest?
  private let content: (AsyncImagePhase) -> Content
  @Environment(\.accessibilityReduceMotion) private var reduced
  @State private var result: (ArtworkRequest, AsyncImagePhase)?

  public init(url: URL?, pixels: Int, @ViewBuilder content: @escaping (AsyncImagePhase) -> Content)
  {
    request = url.map { ArtworkRequest(url: $0, pixels: pixels) }
    self.content = content
  }

  private func phase(_ image: CGImage) -> AsyncImagePhase {
    .success(Image(decorative: image, scale: 1))
  }

  private var current: AsyncImagePhase {
    guard let request else { return .empty }
    if let result, result.0 == request { return result.1 }
    if let image = ArtworkStore.shared.cached(request) { return phase(image) }
    return .empty
  }

  public var body: some View {
    ZStack { content(current) }.task(id: request) {
      guard let request else { return }
      do {
        let cached = ArtworkStore.shared.cached(request) != nil
        let image = try await ArtworkStore.shared.load(request)
        guard !Task.isCancelled else { return }
        withAnimation(reduced || cached ? nil : .easeOut(duration: 0.14)) {
          result = (request, phase(image))
        }
      } catch {
        if !Task.isCancelled { result = (request, .failure(error)) }
      }
    }
  }
}

@MainActor
public func prefetchArtwork(_ urls: [URL], pixels: Int) async {
  // Limit speculative reads so visible posters can still use the connection pool.
  await withTaskGroup(of: Void.self) { group in
    for (index, url) in urls.enumerated() {
      if index >= 2 { await group.next() }
      guard !Task.isCancelled else { break }
      group.addTask(priority: .utility) {
        _ = try? await ArtworkStore.shared.load(ArtworkRequest(url: url, pixels: pixels))
      }
    }
  }
}
