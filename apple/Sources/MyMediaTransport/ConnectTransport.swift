import Foundation
import SwiftProtobuf

package typealias Headers = [String: [String]]

package struct ConnectError: LocalizedError {
  package enum Code: String {
    case aborted, unavailable, unknown
    case invalidArgument = "invalid_argument"
    case deadlineExceeded = "deadline_exceeded"
  }
  package let code: Code
  package let message: String?
  package let exception: Error?

  package init(code: Code, message: String?, exception: Error? = nil) {
    self.code = code
    self.message = message
    self.exception = exception
  }

  package var errorDescription: String? {
    message ?? exception?.localizedDescription ?? code.rawValue
  }
}

// Opt in only for read operations. URLRequest equality alone can ignore the POST body.
package actor PendingReads {
  package static let shared = PendingReads()
  private struct Key: Hashable {
    let url: URL?
    let method: String?
    let headers: [String: String]?
    let body: Data?
    let timeout: TimeInterval
    let policy: UInt
  }
  private struct Flight {
    let task: Task<(Data, URLResponse), Error>
    var readers = Set<UUID>()
  }
  private var flights: [Key: Flight] = [:]
  private let send: @Sendable (URLRequest) async throws -> (Data, URLResponse)

  package init(
    send: @escaping @Sendable (URLRequest) async throws -> (Data, URLResponse) = {
      try await URLSession.shared.data(for: $0)
    }
  ) {
    self.send = send
  }

  package func data(for request: URLRequest) async throws -> (Data, URLResponse) {
    try Task.checkCancellation()
    let key = Key(
      url: request.url, method: request.httpMethod, headers: request.allHTTPHeaderFields,
      body: request.httpBody, timeout: request.timeoutInterval, policy: request.cachePolicy.rawValue
    )
    let reader = UUID()
    if flights[key] == nil {
      flights[key] = Flight(task: Task { try await send(request) })
    }
    flights[key]?.readers.insert(reader)
    guard let task = flights[key]?.task else { throw CancellationError() }
    defer { release(key, reader) }
    return try await withTaskCancellationHandler {
      let result = try await task.value
      try Task.checkCancellation()
      return result
    } onCancel: {
      Task { await self.release(key, reader) }
    }
  }

  private func release(_ key: Key, _ reader: UUID) {
    guard flights[key]?.readers.remove(reader) != nil, flights[key]?.readers.isEmpty == true
    else { return }
    flights.removeValue(forKey: key)?.task.cancel()
  }
}

package struct ConnectTransport: Sendable {
  private let endpoint: String

  package init(_ address: String) throws {
    endpoint = try Self.endpoint(address)
  }

  package static func endpoint(_ address: String) throws -> String {
    guard var parts = URLComponents(string: address),
      let scheme = parts.scheme?.lowercased(), ["http", "https"].contains(scheme),
      let host = parts.host, !host.isEmpty, !host.contains(where: { $0.isWhitespace }),
      parts.user == nil, parts.password == nil, parts.query == nil, parts.fragment == nil
    else { throw URLError(.badURL) }
    // Foundation also returns nil for an empty port or an integer overflow.
    if parts.rangeOfHost?.upperBound != parts.rangeOfPath?.lowerBound {
      guard let port = parts.port, (1...65535).contains(port) else { throw URLError(.badURL) }
    }
    parts.scheme = scheme
    guard var url = parts.url?.absoluteString else { throw URLError(.badURL) }
    while url.hasSuffix("/") { url.removeLast() }
    return url
  }

  private static let streams = URLSession(configuration: .ephemeral)
  private struct Failure: Decodable {
    let code: String
    let message: String?
    var error: ConnectError {
      ConnectError(code: .init(rawValue: code) ?? .unknown, message: message)
    }
  }
  private struct End: Decodable { let error: Failure? }

  func request(_ name: String, streaming: Bool = false, timeout: TimeInterval = 5) throws
    -> URLRequest
  {
    guard let url = URL(string: endpoint + "/" + name) else {
      throw URLError(.badURL)
    }
    var request = URLRequest(
      url: url, timeoutInterval: streaming ? 3600 : timeout)
    request.httpMethod = "POST"
    request.setValue("1", forHTTPHeaderField: "Connect-Protocol-Version")
    request.setValue(
      streaming ? "application/connect+proto" : "application/proto",
      forHTTPHeaderField: "Content-Type")
    return request
  }

  package func invoke<T: Message, U: Message>(
    _ name: String, _ input: T, headers: Headers, shared: Bool = false, timeout: TimeInterval = 5
  )
    async throws -> U
  {
    var req = try request(name, timeout: timeout)
    for (key, values) in headers {
      for value in values { req.addValue(value, forHTTPHeaderField: key) }
    }
    req.httpBody = try input.serializedData()
    let (data, response) =
      shared
      ? try await PendingReads.shared.data(for: req)
      : try await URLSession.shared.data(for: req)
    guard let http = response as? HTTPURLResponse else { throw URLError(.badServerResponse) }
    guard http.statusCode == 200 else {
      if let failure = try? JSONDecoder().decode(Failure.self, from: data) { throw failure.error }
      throw ConnectError(
        code: http.statusCode >= 500 ? .unavailable : .unknown,
        message: HTTPURLResponse.localizedString(forStatusCode: http.statusCode))
    }
    return try U(serializedBytes: data)
  }

  // Connect server streaming uses a flag byte and a big-endian length per envelope.
  package func stream<U: Message>(_ name: String, _ yield: (U) -> Void) async throws {
    var req = try request(name, streaming: true)
    req.httpBody = Data(repeating: 0, count: 5)
    let (bytes, response) = try await Self.streams.bytes(for: req)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    var iterator = bytes.makeAsyncIterator()
    while let flag = try await iterator.next() {
      guard flag == 0 || flag == 2 else { throw URLError(.cannotDecodeContentData) }
      var count = 0
      for _ in 0..<4 {
        guard let byte = try await iterator.next() else { throw URLError(.networkConnectionLost) }
        count = count * 256 + Int(byte)
      }
      guard count <= 16 << 20 else { throw URLError(.dataLengthExceedsMaximum) }
      var data = Data()
      data.reserveCapacity(count)
      for _ in 0..<count {
        guard let byte = try await iterator.next() else { throw URLError(.networkConnectionLost) }
        data.append(byte)
      }
      if flag == 2 {
        if let failure = try JSONDecoder().decode(End.self, from: data).error {
          throw failure.error
        }
        return
      }
      yield(try U(serializedBytes: data))
    }
    throw URLError(.networkConnectionLost)
  }
}
