import Foundation
import ImageIO
import Observation

// A single decoder also bounds peak work when the reader skips several pages
// while ImageIO is still decoding a large scan.
actor LocalComicDecoder {
  static let shared = LocalComicDecoder()

  static func thumbnailLimit(width: Int, height: Int) -> Int? {
    // Inspect dimensions before asking ImageIO for pixels. Give tall strips
    // more resolution than square pages while keeping the same pixel budget.
    guard width > 0, height > 0, width <= 65535, height <= 65535,
      width * height <= 64 * 1024 * 1024
    else { return nil }
    let scale = min(1, sqrt(Double(8 * 1024 * 1024) / Double(width * height)))
    return min(6144, Int(Double(max(width, height)) * scale))
  }

  func decode(_ data: Data) throws -> CGImage {
    try Task.checkCancellation()
    guard data.count <= 32 << 20,
      let source = CGImageSourceCreateWithData(
        data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
      let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
      let width = properties[kCGImagePropertyPixelWidth] as? Int,
      let height = properties[kCGImagePropertyPixelHeight] as? Int,
      let limit = Self.thumbnailLimit(width: width, height: height),
      let image = CGImageSourceCreateThumbnailAtIndex(
        source, 0,
        [
          kCGImageSourceCreateThumbnailFromImageAlways: true,
          kCGImageSourceCreateThumbnailWithTransform: true,
          kCGImageSourceShouldCacheImmediately: true,
          kCGImageSourceThumbnailMaxPixelSize: limit,
        ] as CFDictionary),
      CGImageSourceGetStatusAtIndex(source, 0) == .statusComplete
    else { throw URLError(.cannotDecodeContentData) }
    return image
  }
}

@MainActor @Observable
final class LocalComicPages {
  let total: Int
  private(set) var index: Int
  private(set) var request = 0
  private(set) var image: CGImage?
  private(set) var failed = false

  init(total: Int, start: Int) {
    self.total = max(0, total)
    index = (0..<max(0, total)).contains(start) ? start : 0
  }

  func target(_ input: String) -> Int? {
    let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
    guard text.allSatisfy({ $0.isASCII && $0.isNumber }),
      let page = Int(text), page > 0, page <= total
    else { return nil }
    return page - 1
  }

  func show(_ next: Int) {
    guard (0..<total).contains(next), next != index else { return }
    index = next
    retry()
  }

  func retry() {
    image = nil
    failed = false
    request += 1
  }

  func swipe(_ delta: CGSize, rightToLeft: Bool) {
    guard abs(delta.width) >= 48, abs(delta.width) > abs(delta.height) * 1.5 else { return }
    let forward = rightToLeft ? delta.width > 0 : delta.width < 0
    show(index + (forward ? 1 : -1))
  }

  func load(
    _ token: Int, fetch: (Int) async throws -> Data, report: (Int) -> Void
  ) async {
    guard token == request, total > 0, image == nil, !failed, !Task.isCancelled else { return }
    do {
      let bytes = try await fetch(index)
      guard token == request, !Task.isCancelled else { return }
      let page = try await LocalComicDecoder.shared.decode(bytes)
      guard token == request, !Task.isCancelled else { return }
      image = page
      failed = false
      report(index)
    } catch {
      if token == request && !Task.isCancelled { failed = true }
    }
  }
}
