import Connect
import Foundation

public enum StatusClient {
  // Reuse connections across RPCs without letting long-lived streams occupy the unary pool.
  private static let requests = URLSessionHTTPClient()
  private static let streams = URLSessionHTTPClient()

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

  static func client(_ address: String, streaming: Bool = false) throws
    -> Mymedia_V1_SystemServiceClient
  {
    let url = try endpoint(address)
    let config = ProtocolClientConfig(host: url, codec: ProtoCodec(), timeout: streaming ? nil : 5)
    return Mymedia_V1_SystemServiceClient(
      client: ProtocolClient(httpClient: streaming ? streams : requests, config: config))
  }
  public static func fetch(_ address: String) async throws -> ServiceStatus {
    let data = try await client(address).getStatus(request: .init()).result.get()
    return ServiceStatus(data)
  }
  public static func tasks(_ address: String, id: String = "") async throws -> [ScanTask] {
    var req = Mymedia_V1_ListTasksRequest()
    req.id = id
    return try await client(address).listTasks(request: req).result.get().tasks.map(ScanTask.init)
  }
  public static func watch(_ address: String) throws -> AsyncThrowingStream<[ScanTask], Error> {
    let service = try client(address, streaming: true)
    let stream = service.watchTasks()
    return AsyncThrowingStream(bufferingPolicy: .bufferingNewest(1)) { sink in
      let worker = Task {
        defer { withExtendedLifetime(service) {} }
        do {
          try stream.send(.init())
          for await event in stream.results() {
            switch event {
            case .headers: continue
            case .message(let snapshot): sink.yield(snapshot.tasks.map(ScanTask.init))
            case .complete(_, let error, _):
              sink.finish(throwing: error)
              return
            }
          }
          sink.finish()
        } catch { sink.finish(throwing: error) }
      }
      sink.onTermination = { _ in
        worker.cancel()
        stream.cancel()
      }
    }
  }
}
