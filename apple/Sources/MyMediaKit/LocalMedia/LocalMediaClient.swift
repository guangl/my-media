import Foundation
import MyMediaAPI
import MyMediaTransport

struct LocalMediaPosition: Equatable, Sendable {
  var index: Int = 0
  var positionMs: Int = 0
  var fraction: Double = 0
}

struct LocalMediaProgress: Codable, Equatable, Sendable {
  let version: Int
  let index: Int
  let positionMs: Int
  let fraction: Double

  init(version: Int = 0, position: LocalMediaPosition = .init()) {
    self.version = version
    index = position.index
    positionMs = position.positionMs
    fraction = position.fraction
  }

  var position: LocalMediaPosition {
    LocalMediaPosition(index: index, positionMs: positionMs, fraction: fraction)
  }
}

struct LocalMediaKey: Hashable, Codable, Sendable {
  let address: String
  let id: String
  let revision: String
}

enum LocalMediaError: Error {
  case unavailable
  case conflict(LocalMediaProgress)
  case rejected
}

struct LocalMediaClient: Sendable {
  typealias Send = @Sendable (URLRequest) async throws -> (Data, URLResponse)
  let key: LocalMediaKey
  private let base: URL
  private let send: Send

  init(
    key: LocalMediaKey,
    send: @escaping Send = { try await URLSession.shared.data(for: $0) }
  ) throws {
    guard UUID(uuidString: key.id) != nil, let revision = Int64(key.revision), revision >= 0,
      String(revision) == key.revision,
      let url = URL(string: try ConnectTransport.endpoint(key.address))
    else { throw URLError(.badURL) }
    self.key = key
    self.send = send
    base = url.appending(path: "api/local-media")
  }

  init(address: String, item: Clip) throws {
    try self.init(key: .init(address: address, id: item.id, revision: item.revision))
  }

  private var resource: URL { base.appending(path: key.id + "/" + key.revision) }
  var audioURL: URL { resource.appending(path: "audio") }

  func enabled() async throws -> Bool {
    struct Capabilities: Decodable { let enabled: Bool }
    let result = try await request(base.appending(path: "capabilities"))
    return try JSONDecoder().decode(Capabilities.self, from: result).enabled
  }

  func page(_ index: Int) async throws -> Data {
    try await request(resource.appending(path: "pages/\(index)"), timeout: 30)
  }

  func chapter(_ index: Int) async throws -> String {
    let data = try await request(resource.appending(path: "chapters/\(index)"), timeout: 30)
    guard let text = String(data: data, encoding: .utf8), !text.isEmpty else {
      throw URLError(.cannotDecodeContentData)
    }
    return text
  }

  func progress(_ update: LocalMediaProgress? = nil) async throws -> LocalMediaProgress {
    let data = try await request(resource.appending(path: "progress"), update: update)
    return try Self.decode(data)
  }

  private static func decode(_ data: Data) throws -> LocalMediaProgress {
    let result = try JSONDecoder().decode(LocalMediaProgress.self, from: data)
    guard result.version >= 0, (0..<20_000).contains(result.index),
      result.positionMs >= 0, (0...1).contains(result.fraction)
    else { throw URLError(.cannotParseResponse) }
    return result
  }

  private func request(
    _ url: URL, timeout: TimeInterval = 6, update: LocalMediaProgress? = nil
  ) async throws -> Data {
    var request = URLRequest(
      url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeout)
    if let update {
      request.httpMethod = "PUT"
      request.httpBody = try JSONEncoder().encode(update)
      request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    }
    let (data, response) = try await send(request)
    try Task.checkCancellation()
    switch (response as? HTTPURLResponse)?.statusCode {
    case 200: return data
    case 404, 410: throw LocalMediaError.unavailable
    case 409: throw LocalMediaError.conflict(try Self.decode(data))
    case 400, 403, 422: throw LocalMediaError.rejected
    default: throw URLError(.badServerResponse)
    }
  }
}

struct LocalMediaDirectory {
  typealias Unit = Mymedia_V1_ContentUnit
  var units: [Unit] = []
  var total = 0

  mutating func append(_ page: CatalogClient.Page) throws {
    guard !page.contents.isEmpty, units.isEmpty || Int(page.total) == total,
      units.count + page.contents.count <= Int(page.total)
    else { throw LocalMediaError.unavailable }
    total = Int(page.total)
    units.append(contentsOf: page.contents)
  }

  func next(_ catalog: CatalogClient, library: String, id: String) async throws -> Self {
    var request = CatalogClient.Request()
    request.libraryID = library
    request.contentsID = id
    request.offset = UInt32(units.count)
    var result = self
    try await result.append(catalog.fetch(request))
    return result
  }

  static func load(
    _ catalog: CatalogClient, library: String, item: Clip, comic: Bool
  ) async throws -> Self {
    var directory = Self()
    repeat {
      directory = try await directory.next(catalog, library: library, id: item.id)
    } while !comic && directory.units.count < directory.total
    return directory
  }
}
