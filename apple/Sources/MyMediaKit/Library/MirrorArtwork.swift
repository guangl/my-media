import Foundation
import MyMediaUI

enum MirrorArtwork {
  static func fetch(_ url: URL) async throws -> Data {
    let bytes = try await ArtworkBytes.shared.load(url, download: downloadImage)
    guard bytes.count <= 8 << 20 else { throw URLError(.dataLengthExceedsMaximum) }
    return bytes
  }

  private static func downloadImage(_ url: URL) async throws -> Data {
    let (file, response) = try await URLSession.shared.download(
      for: URLRequest(url: url, timeoutInterval: 8))
    defer { try? FileManager.default.removeItem(at: file) }
    guard (response as? HTTPURLResponse)?.statusCode == 200,
      let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= 8 << 20
    else { throw URLError(.badServerResponse) }
    return try Data(contentsOf: file)
  }

}
