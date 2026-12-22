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

  // MyMedia changes these URLs when the source image changes. Unversioned paths still expire.
  var isVersioned: Bool {
    if isTMDBImage { return true }
    let name = url.lastPathComponent
    let directory = url.deletingLastPathComponent().lastPathComponent
    guard url.deletingLastPathComponent().deletingLastPathComponent().lastPathComponent == "images",
      name.hasSuffix(".webp")
    else { return false }
    if directory == "catalog", name.hasPrefix("v2-") {
      let ids = name.dropFirst(3).dropLast(5)
      return ids.count == 73 && ids.dropFirst(36).first == "-"
        && UUID(uuidString: String(ids.prefix(36))) != nil
        && UUID(uuidString: String(ids.suffix(36))) != nil
    }
    guard directory == "posters", name.count > 64,
      name.prefix(64).allSatisfy({ $0.isHexDigit })
    else { return false }
    return ["-240-q82-v1.webp", "-480-q82-v1.webp", "-960-q82-v1.webp", "-1440-q90-v1.webp"]
      .contains(String(name.dropFirst(64)))
  }

  var isTMDBImage: Bool {
    url.scheme == "https" && url.host == "image.tmdb.org" && url.path.hasPrefix("/t/p/")
  }

  fileprivate static let artworkSession: URLSession = {
    let config = URLSessionConfiguration.default
    config.urlCache = URLCache(
      memoryCapacity: 8 << 20, diskCapacity: 128 << 20,
      directory:
        URL.cachesDirectory.appending(path: "MyMediaArtwork"))
    return URLSession(configuration: config)
  }()

  func fetch() async throws -> CGImage {
    let data = try await ArtworkBytes.shared.load(url)
    try Task.checkCancellation()
    return try Self.decode(data, pixels: pixels)
  }
}

// Library cards already draw their own fallback icon; skip the shared SVG redirect.
private final class CoverRedirect: NSObject, URLSessionTaskDelegate {
  static let shared = CoverRedirect()
  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse,
    newRequest request: URLRequest
  ) async -> URLRequest? {
    if response.statusCode == 307, response.url?.path.contains("/manage/cover/") == true,
      request.url?.path.hasPrefix("/art/") == true, request.url?.pathExtension == "svg"
    {
      return nil
    }
    return request
  }
}

// Share the original bytes across display sizes, prefetch and poster tint extraction.
public actor ArtworkBytes {
  public static let shared = ArtworkBytes()
  private final class Entry {
    let data: Data
    let created = ContinuousClock.now
    init(_ data: Data) { self.data = data }
  }
  private let cache = NSCache<NSURL, Entry>()
  private let fetch: @Sendable (URL) async throws -> Data
  private struct Download {
    let task: Task<Data, Error>
    var readers = Set<UUID>()
  }
  private var pending: [URL: Download] = [:]

  init(
    fetch: @escaping @Sendable (URL) async throws -> Data = { url in
      let session =
        ArtworkRequest(url: url, pixels: 0).isTMDBImage
        ? ArtworkRequest.artworkSession : URLSession.shared
      let (data, response) = try await session.data(from: url, delegate: CoverRedirect.shared)
      guard (response as? HTTPURLResponse)?.statusCode == 200,
        CGImageSourceCreateWithData(data as CFData, nil) != nil
      else { throw URLError(.badServerResponse) }
      return data
    }
  ) {
    self.fetch = fetch
    cache.totalCostLimit = 16 << 20
    cache.countLimit = 128
  }

  public func load(
    _ url: URL, download: (@Sendable (URL) async throws -> Data)? = nil
  ) async throws -> Data {
    try Task.checkCancellation()
    if let entry = cache.object(forKey: url as NSURL),
      ArtworkRequest(url: url, pixels: 0).isVersioned
        || entry.created.duration(to: .now) < .seconds(60)
    {
      return entry.data
    }
    let reader = UUID()
    if pending[url] == nil {
      let source = download ?? fetch
      pending[url] = Download(task: Task { try await source(url) })
    }
    pending[url]?.readers.insert(reader)
    guard let task = pending[url]?.task else { throw CancellationError() }
    defer { release(url, reader) }
    return try await withTaskCancellationHandler {
      let data = try await task.value
      try Task.checkCancellation()
      cache.setObject(Entry(data), forKey: url as NSURL, cost: data.count)
      return data
    } onCancel: {
      Task { await self.release(url, reader) }
    }
  }

  private func release(_ url: URL, _ reader: UUID) {
    guard pending[url]?.readers.remove(reader) != nil, pending[url]?.readers.isEmpty == true
    else { return }
    pending.removeValue(forKey: url)?.task.cancel()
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
      request.isVersioned || entry.created.duration(to: .now) < .seconds(60)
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
