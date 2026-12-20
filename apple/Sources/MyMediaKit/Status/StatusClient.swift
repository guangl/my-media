import Foundation

public enum StatusClient {
  static func endpoint(_ address: String) throws -> String {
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

  static func client(_ address: String) throws -> SystemRPC {
    try SystemRPC(endpoint: endpoint(address))
  }
  public static func fetch(_ address: String) async throws -> ServiceStatus {
    let data = try await client(address).getStatus(request: .init())
    return ServiceStatus(data)
  }
  public static func tasks(_ address: String, id: String = "") async throws -> [ScanTask] {
    var req = Mymedia_V1_ListTasksRequest()
    req.id = id
    return try await client(address).listTasks(request: req).tasks.map(ScanTask.init)
  }
  public static func watch(_ address: String) throws -> AsyncThrowingStream<[ScanTask], Error> {
    let service = try client(address)
    return AsyncThrowingStream(bufferingPolicy: .bufferingNewest(1)) { sink in
      let worker = Task {
        do {
          try await service.watchTasks { snapshot in
            sink.yield(snapshot.tasks.map(ScanTask.init))
          }
          sink.finish()
        } catch { sink.finish(throwing: error) }
      }
      sink.onTermination = { _ in worker.cancel() }
    }
  }
}
