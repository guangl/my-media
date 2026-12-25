import Foundation

public enum MediaTransfer {
  private enum TransferFailure: Error {
    case sessionInvalidated
    case temporarilyUnavailable
  }

  public static func checkedResponse(_ response: URLResponse, status: Int) throws -> HTTPURLResponse
  {
    guard let http = response as? HTTPURLResponse else { throw URLError(.badServerResponse) }
    switch http.statusCode {
    case status: return http
    case 404, 410, 412: throw TransferFailure.sessionInvalidated
    case 408, 502, 503, 504: throw TransferFailure.temporarilyUnavailable
    default: throw URLError(.badServerResponse)
    }
  }

  public static func renewingSession(
    isolation: isolated (any Actor)? = #isolation, _ attempt: () async throws -> Void
  ) async throws {
    do {
      try await attempt()
    } catch TransferFailure.sessionInvalidated {
      // A server restart loses session URLs. Reopen once and revalidate the persisted ETag.
      try Task.checkCancellation()
      try await attempt()
    }
  }

  public static func transient(_ error: Error) -> Bool {
    if case TransferFailure.temporarilyUnavailable = error { return true }
    if let code = (error as? URLError)?.code {
      return [
        .timedOut, .cannotFindHost, .cannotConnectToHost, .networkConnectionLost,
        .dnsLookupFailed, .notConnectedToInternet,
      ].contains(code)
    }
    return false
  }

  public static func ranges(
    url: URL, tag: String, remaining: (start: Int64, size: Int64), block: Int64, limit: Int
  )
    -> [URLRequest]
  {
    let (start, size) = remaining
    var offset = start
    var parts = [URLRequest]()
    while block > 0 && offset >= 0 && offset < size && parts.count < limit {
      let end = offset + min(size - offset, block)
      var part = URLRequest(url: url)
      part.setValue(tag, forHTTPHeaderField: "If-Match")
      part.setValue("bytes=\(offset)-\(end - 1)", forHTTPHeaderField: "Range")
      parts.append(part)
      offset = end
    }
    return parts
  }

  /// Validate the representation and byte interval before the caller writes to disk.
  public static func validatedEnd(
    response: URLResponse, tag: String, remaining: (start: Int64, size: Int64), start: Int64,
    count: Int
  ) throws -> Int64 {
    let (received, size) = remaining
    let http = try checkedResponse(response, status: 206)
    guard count > 0, received >= 0, start >= received, start <= size,
      size - start >= Int64(count)
    else { throw URLError(.badServerResponse) }
    let end = start + Int64(count)
    guard http.value(forHTTPHeaderField: "ETag") == tag,
      http.value(forHTTPHeaderField: "Content-Range") == "bytes \(start)-\(end - 1)/\(size)"
    else { throw URLError(.badServerResponse) }
    return end
  }
}
