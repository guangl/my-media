import Foundation
import MyMediaTransport

extension DownloadStore {
  private enum TransferFailure: Error {
    case sessionInvalidated
    case temporarilyUnavailable
  }

  static func checkedResponse(_ response: URLResponse, status: Int) throws -> HTTPURLResponse {
    guard let http = response as? HTTPURLResponse else { throw URLError(.badServerResponse) }
    switch http.statusCode {
    case status: return http
    case 404, 410, 412: throw TransferFailure.sessionInvalidated
    case 408, 502, 503, 504: throw TransferFailure.temporarilyUnavailable
    default: throw URLError(.badServerResponse)
    }
  }

  static func renewingSession(_ attempt: () async throws -> Void) async throws {
    do {
      try await attempt()
    } catch TransferFailure.sessionInvalidated {
      // A server restart loses session URLs. Reopen once and revalidate the persisted ETag.
      try Task.checkCancellation()
      try await attempt()
    }
  }

  static func transient(_ error: Error) -> Bool {
    if case TransferFailure.temporarilyUnavailable = error { return true }
    if let code = (error as? URLError)?.code {
      return [
        .timedOut, .cannotFindHost, .cannotConnectToHost, .networkConnectionLost,
        .dnsLookupFailed, .notConnectedToInternet,
      ].contains(code)
    }
    guard let rpc = error as? ConnectError else { return false }
    if let cause = rpc.exception as? URLError { return transient(cause) }
    return [.unavailable, .deadlineExceeded].contains(rpc.code)
  }

}
