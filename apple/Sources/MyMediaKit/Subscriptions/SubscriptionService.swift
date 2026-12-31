import Foundation
import MyMediaTransport

struct SubscriptionRequest: Encodable, Sendable {
  var kind: String?
  var query: String?
  var season: Int?
  var key: String?
  var show: SubscriptionShow?
  var seasons: [Int]?
  var keys: [String]?
  var enabled: Bool?
  var tag: String?
  var link: String?
  var disconnect: Bool?
  var minutes: Int?
  var compact: Bool?
  var all: Bool?
  var operation: String?
  var role: String?
  var ref: String?
  var name: String?
  var creditFilter: String?
  var includeFC2: Bool?
  var releaseDate: String?
  var bgm: Int?
  var libraryId: String?
  var groupId: String?
  var links: String?
  var body: String?
  var reverse: Bool?

  enum CodingKeys: String, CodingKey {
    case kind, season, key, show, seasons, keys, enabled, tag, link, disconnect, minutes, compact
    case libraryId, groupId, links, body, reverse
    case query = "q"
    case operation = "op"
    case role, ref, name, all, creditFilter, includeFC2, releaseDate, bgm
  }
}

/// Scope read sharing to the connection. Neither private searches nor ordinary
/// snapshots should be retained after the last in-flight reader is finished.
struct SubscriptionTransport: Sendable {
  typealias Fetch = @Sendable (URLRequest) async throws -> (Data, URLResponse)

  static let shared: SubscriptionTransport = {
    let configuration = URLSessionConfiguration.default
    configuration.urlCache = nil
    let session = URLSession(
      configuration: configuration, delegate: SubscriptionRedirect(), delegateQueue: nil)
    return SubscriptionTransport { try await session.data(for: $0) }
  }()

  let reads: PendingReads
  let send: Fetch

  init(_ fetch: @escaping Fetch) {
    reads = PendingReads(send: fetch)
    send = fetch
  }
}

struct SubscriptionService: Sendable {
  let address: String
  private let transport: SubscriptionTransport

  init(address: String, transport: SubscriptionTransport = .shared) {
    self.address = address
    self.transport = transport
  }

  func state() async throws -> SubscriptionSnapshot {
    try JSONDecoder().decode(
      SubscriptionSnapshot.self, from: await send("state", .init(compact: true)))
  }

  func library() async throws -> SubscriptionLibrary {
    try await SubscriptionLibrary(state())
  }

  func discover(_ request: SubscriptionRequest) async throws -> AirListings {
    // A server restart can reset an open connection, then refuse new ones.
    // Only replay the public calendar, never a search term or a subscription change.
    let calendar = request.kind == "anime" && (request.query ?? "").isEmpty
    var delays = [1, 3, 5, 8].makeIterator()
    while true {
      do {
        let shows = try await find(request)
        return AirListings(shows.filter { $0.kind == nil || $0.kind == request.kind })
      } catch let error as URLError
        where calendar && [.networkConnectionLost, .cannotConnectToHost].contains(error.code)
      {
        guard let delay = delays.next() else { throw error }
        try await Task.sleep(for: .seconds(delay))
      }
    }
  }

  func find(_ request: SubscriptionRequest) async throws -> [SubscriptionShow] {
    let bytes = try await send("discover", request)
    try Task.checkCancellation()
    return try JSONDecoder().decode([SubscriptionShow].self, from: bytes)
  }

  func seasons(for show: SubscriptionShow) async throws -> [Int] {
    guard show.kind == "series", let ref = show.ref else { return [] }
    struct Listing: Decodable { let seasons: [Int] }
    let bytes = try await send("seasons", .init(ref: ref))
    let numbers = try JSONDecoder().decode(Listing.self, from: bytes).seasons
    guard numbers.allSatisfy({ (1...999).contains($0) }),
      numbers == Set(numbers).sorted()
    else { throw URLError(.cannotParseResponse) }
    return numbers
  }

  func details(for show: SubscriptionShow) async throws -> SubscriptionDetails? {
    let request = SubscriptionRequest(
      kind: show.kind, season: show.season, ref: show.ref, releaseDate: show.releaseDate,
      bgm: show.bgm > 0 ? show.bgm : nil)
    let bytes = try await send("details", request)
    try Task.checkCancellation()
    let result = try JSONDecoder().decode(SubscriptionDetails?.self, from: bytes)
    return result?.hasContent == true ? result : nil
  }

  func makeRequest(_ action: String, _ body: SubscriptionRequest) throws -> URLRequest {
    guard let url = URL(string: address)?.appending(path: "api/subscriptions/" + action) else {
      throw URLError(.badURL)
    }
    var request = URLRequest(
      url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 180)
    request.httpMethod = "POST"
    request.setValue("no-store", forHTTPHeaderField: "Cache-Control")
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    let encoder = JSONEncoder()
    encoder.outputFormatting = .sortedKeys
    request.httpBody = try encoder.encode(body)
    return request
  }

  func send(_ action: String, _ body: SubscriptionRequest = SubscriptionRequest()) async throws
    -> Data
  {
    let request = try makeRequest(action, body)
    let result: (Data, URLResponse)
    if ["state", "discover", "preview", "details", "seasons"].contains(action) {
      result = try await transport.reads.data(for: request)
    } else {
      result = try await transport.send(request)
    }
    guard (result.1 as? HTTPURLResponse)?.statusCode == 200 else {
      let reason = try? JSONDecoder().decode([String: String].self, from: result.0)
      throw NSError(
        domain: "Subscription", code: 1,
        userInfo: [
          NSLocalizedDescriptionKey: reason?["detail"] ?? "订阅服务不可用"
        ])
    }
    return result.0
  }
}

/// An HTTP 307/308 can otherwise forward the complete POST body to a different host.
final class SubscriptionRedirect: NSObject, URLSessionTaskDelegate {
  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse,
    newRequest request: URLRequest
  ) async -> URLRequest? {
    guard let from = response.url, let destination = request.url,
      from.scheme == destination.scheme, from.host == destination.host,
      from.port == destination.port
    else { return nil }
    return request
  }
}
