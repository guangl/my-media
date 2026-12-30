import Foundation
import ImageIO
import MediaArtworkCore
import SwiftUI

struct ArtworkRequest: Hashable, Sendable {
  let url: URL
  let pixels: Int
  var key: NSString { "\(pixels):\(url.absoluteString)" as NSString }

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
    return try ArtworkDecoder.decode(data, pixels: pixels)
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

public enum ArtworkBytes {
  public static let shared = ArtworkCache(
    immutable: { ArtworkRequest(url: $0, pixels: 0).isVersioned },
    fetch: { url in
      let session =
        ArtworkRequest(url: url, pixels: 0).isTMDBImage
        ? ArtworkRequest.artworkSession : URLSession.shared
      let (data, response) = try await session.data(from: url, delegate: CoverRedirect.shared)
      guard (response as? HTTPURLResponse)?.statusCode == 200,
        CGImageSourceCreateWithData(data as CFData, nil) != nil
      else { throw URLError(.badServerResponse) }
      return data
    })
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

extension EnvironmentValues {
  @Entry package var artworkRefresh = 0
}

public struct MediaArtwork<Content: View>: View {
  private let request: ArtworkRequest?
  private let content: (AsyncImagePhase) -> Content
  @Environment(\.accessibilityReduceMotion) private var reduced
  @Environment(\.artworkRefresh) private var refresh
  @State private var retry = 0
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
    }.id(retry)
      .onChange(of: refresh) {
        // A successful page refresh can follow a brief loss of connectivity.
        // Only restart requests that already failed, leaving images in flight alone.
        guard current.error != nil else { return }
        result = nil
        retry += 1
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
