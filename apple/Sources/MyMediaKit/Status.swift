import Connect
import Foundation

public struct ServiceStatus: Sendable {
  public let version: String
  public let database: String
  public let initialized: Bool
}

public struct ScanTask: Identifiable, Sendable, Equatable {
  public let id: String
  public let library: String
  public let status: String
  public let reason: String
  public let files: UInt32
  public let completedRoots: UInt32
  public let totalRoots: UInt32
  public let speed: Double
  public let etaSeconds: UInt32
  init(_ row: Mymedia_V1_Task) {
    id = row.id
    library = row.library
    status = row.status
    reason = row.reason
    files = row.files
    completedRoots = row.completedRoots
    totalRoots = row.totalRoots
    speed = row.speed
    etaSeconds = row.etaSeconds
  }
}

public enum StatusClient {
  private static func client(_ address: String, streaming: Bool = false) throws
    -> Mymedia_V1_SystemServiceClient
  {
    guard let base = URL(string: address),
      ["http", "https"].contains(base.scheme?.lowercased() ?? ""),
      let host = base.host, !host.isEmpty, base.user == nil, base.password == nil,
      base.query == nil, base.fragment == nil
    else { throw URLError(.badURL) }
    var url = base.absoluteString
    while url.hasSuffix("/") { url.removeLast() }
    let config = ProtocolClientConfig(host: url, codec: ProtoCodec(), timeout: streaming ? nil : 5)
    return Mymedia_V1_SystemServiceClient(client: ProtocolClient(config: config))
  }
  public static func fetch(_ address: String) async throws -> ServiceStatus {
    let data = try await client(address).getStatus(request: .init()).result.get()
    return ServiceStatus(
      version: data.version, database: data.database, initialized: data.initialized)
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
