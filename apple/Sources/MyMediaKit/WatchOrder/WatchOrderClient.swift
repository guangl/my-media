import Foundation

enum WatchOrderClient {
  static func fetch(_ address: String, item: String) async throws -> [WatchCandidate] {
    guard let url = URL(string: address)?.appending(path: "api/watch-order/" + item)
    else { throw URLError(.badURL) }
    let (data, response) = try await URLSession.shared.data(from: url)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode([WatchCandidate].self, from: data)
  }
}
