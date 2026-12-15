import Foundation
import ImageIO
import SwiftData

extension Clip {
  var offlineImages: Set<String> {
    Set(
      [thumbnail, detail("backdrop")].filter {
        $0.hasPrefix("/images/") || $0.hasPrefix("https://image.tmdb.org/t/p/w500/")
      })
  }
}

@Model final class MirrorImage {
  #Index<MirrorImage>([\.server, \.path], [\.server, \.retry, \.cachedAt])
  var server: String
  var path: String
  var references: Int
  var retry: Date
  var cachedAt: Date?
  var byteCount: Int?
  @Attribute(.externalStorage) var bytes: Data?

  init(server: String, path: String, references: Int) {
    self.server = server
    self.path = path
    self.references = references
    retry = .distantPast
  }

  static func decode(_ data: Data) -> CGImage? {
    guard data.count <= 8 << 20, let source = CGImageSourceCreateWithData(data as CFData, nil)
    else { return nil }
    return CGImageSourceCreateThumbnailAtIndex(
      source, 0,
      [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceThumbnailMaxPixelSize: 1280,
        kCGImageSourceCreateThumbnailWithTransform: true,
      ] as CFDictionary)
  }
}

extension MirrorImage {
  static var budget: Int {
    let capacity = UserDefaults.standard.integer(forKey: "mirrorImageMiB")
    return (capacity > 0 ? min(capacity, 8192) : 1024) << 20
  }

  static func trim(_ context: ModelContext, state: MirrorCheckpoint, limit: Int) throws {
    let server = state.server
    let stored = Date.distantFuture
    var request = FetchDescriptor<MirrorImage>(
      predicate: #Predicate { $0.server == server && $0.retry == stored },
      sortBy: [SortDescriptor(\.cachedAt)])
    // Old stores lack byte counts. Limit the number of external blobs faulted at once.
    request.fetchLimit = 4
    while state.imageBytes > max(0, limit) {
      do {
        let batch = try context.fetch(request)
        guard !batch.isEmpty else { throw URLError(.cannotDecodeContentData) }
        for image in batch where state.imageBytes > max(0, limit) {
          guard let count = image.byteCount ?? image.bytes?.count else {
            throw URLError(.cannotDecodeContentData)
          }
          state.imageBytes -= count
          state.imageCount -= 1
          image.bytes = nil
          image.byteCount = nil
          image.cachedAt = nil
          image.retry = .distantPast
        }
        try context.save()
      } catch {
        context.rollback()
        throw error
      }
    }
  }
}
