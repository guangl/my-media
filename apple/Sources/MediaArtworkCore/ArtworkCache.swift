import Foundation
import ImageIO

public enum ArtworkDecoder {
  public static func decode(_ data: Data, pixels: Int) throws -> CGImage {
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
}

// Share the original bytes across display sizes, prefetch and poster tint extraction.
public actor ArtworkCache {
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

  private let immutable: @Sendable (URL) -> Bool

  public init(
    immutable: @escaping @Sendable (URL) -> Bool = { _ in false },
    fetch: @escaping @Sendable (URL) async throws -> Data
  ) {
    self.immutable = immutable
    self.fetch = fetch
    cache.totalCostLimit = 16 << 20
    cache.countLimit = 128
  }

  public func load(
    _ url: URL, download: (@Sendable (URL) async throws -> Data)? = nil
  ) async throws -> Data {
    try Task.checkCancellation()
    if let entry = cache.object(forKey: url as NSURL),
      immutable(url)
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
