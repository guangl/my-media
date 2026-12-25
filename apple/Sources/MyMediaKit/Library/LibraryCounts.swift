import Foundation
import MyMediaAPI
import MyMediaTransport

struct LibraryCounts: Decodable, Sendable {
  struct Entry: Decodable {
    let id: String
    let files: Int
    let works: Int?

    var caption: String {
      if let works, works > 0 { return "\(works) 部" }
      return "\(files) 个文件"
    }
  }

  let libraries: [Entry]

  func visible(_ sources: [Mymedia_V1_Library]) -> [Mymedia_V1_Library] {
    let empty = Set(libraries.filter { $0.files == 0 && ($0.works ?? 0) == 0 }.map(\.id))
    return sources.filter { !empty.contains($0.id) }
  }

  static func load(_ address: String) async throws -> Self {
    guard let url = URL(string: address)?.appending(path: "manage/summary") else {
      throw URLError(.badURL)
    }
    let request = URLRequest(
      url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 5)
    let (data, response) = try await PendingReads.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode(Self.self, from: data)
  }
}
