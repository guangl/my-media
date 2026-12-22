import Foundation
import SwiftProtobuf

typealias Headers = [String: [String]]

struct ConnectError: LocalizedError {
  enum Code: String {
    case aborted, unavailable, unknown
    case invalidArgument = "invalid_argument"
    case deadlineExceeded = "deadline_exceeded"
  }
  let code: Code
  let message: String?
  var exception: Error?
  var errorDescription: String? { message ?? exception?.localizedDescription ?? code.rawValue }
}

// Opt in only for read operations. URLRequest equality alone can ignore the POST body.
actor PendingReads {
  static let shared = PendingReads()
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

  init(
    send: @escaping @Sendable (URLRequest) async throws -> (Data, URLResponse) = {
      try await URLSession.shared.data(for: $0)
    }
  ) {
    self.send = send
  }

  func data(for request: URLRequest) async throws -> (Data, URLResponse) {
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

struct SystemRPC: Sendable {
  let endpoint: String
  private static let streams = URLSession(configuration: .ephemeral)
  private struct Failure: Decodable {
    let code: String
    let message: String?
    var error: ConnectError {
      ConnectError(code: .init(rawValue: code) ?? .unknown, message: message)
    }
  }
  private struct End: Decodable { let error: Failure? }

  private func request(_ name: String, streaming: Bool = false) throws -> URLRequest {
    guard let url = URL(string: endpoint + "/mymedia.v1.SystemService/" + name) else {
      throw URLError(.badURL)
    }
    var request = URLRequest(
      url: url, timeoutInterval: streaming ? 3600 : name == "Playback" ? 600 : 5)
    request.httpMethod = "POST"
    request.setValue("1", forHTTPHeaderField: "Connect-Protocol-Version")
    request.setValue(
      streaming ? "application/connect+proto" : "application/proto",
      forHTTPHeaderField: "Content-Type")
    return request
  }

  private func invoke<T: Message, U: Message>(_ name: String, _ input: T, headers: Headers)
    async throws -> U
  {
    var req = try request(name)
    for (key, values) in headers {
      for value in values { req.addValue(value, forHTTPHeaderField: key) }
    }
    req.httpBody = try input.serializedData()
    let shared: Bool
    switch name {
    case "Catalog": shared = (input as? Mymedia_V1_CatalogRequest)?.sort != "random"
    case "GetStatus", "ListLibraries", "ListTasks": shared = true
    case "WatchState": shared = (input as? WatchRequest)?.action == "resume"
    default: shared = false
    }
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
  func watchTasks(_ yield: (Mymedia_V1_WatchTasksResponse) -> Void) async throws {
    var req = try request("WatchTasks", streaming: true)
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
      yield(try Mymedia_V1_WatchTasksResponse(serializedBytes: data))
    }
    throw URLError(.networkConnectionLost)
  }
  func libraryChanges(request: Mymedia_V1_LibraryChangesRequest, headers: Headers = [:])
    async throws -> Mymedia_V1_LibraryChangesResponse
  { try await invoke("LibraryChanges", request, headers: headers) }
  func shelf(request: Mymedia_V1_ShelfRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_ShelfResponse
  { try await invoke("Shelf", request, headers: headers) }
  func playback(request: Mymedia_V1_PlaybackRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_PlaybackResponse
  { try await invoke("Playback", request, headers: headers) }
  func watchState(request: Mymedia_V1_WatchStateRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_WatchStateResponse
  { try await invoke("WatchState", request, headers: headers) }
  func catalog(request: Mymedia_V1_CatalogRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_CatalogResponse
  { try await invoke("Catalog", request, headers: headers) }
  func listLibraries(request: Mymedia_V1_ListLibrariesRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_ListLibrariesResponse
  { try await invoke("ListLibraries", request, headers: headers) }
  func listTasks(request: Mymedia_V1_ListTasksRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_ListTasksResponse
  { try await invoke("ListTasks", request, headers: headers) }
  func getStatus(request: Mymedia_V1_GetStatusRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_GetStatusResponse
  { try await invoke("GetStatus", request, headers: headers) }
  func manageTask(request: Mymedia_V1_ManageTaskRequest) async throws
    -> Mymedia_V1_ManageTaskResponse
  { try await invoke("ManageTask", request, headers: [:]) }
}
