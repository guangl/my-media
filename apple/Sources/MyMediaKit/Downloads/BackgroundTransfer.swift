import Foundation

#if os(iOS)
  import SwiftData
  import UIKit

  // The system owns the network transfer. Only the main actor commits offsets in SwiftData.
  @MainActor final class BackgroundTransfer: NSObject, URLSessionDownloadDelegate {
    static let shared = BackgroundTransfer()
    static let identifier = (Bundle.main.bundleIdentifier ?? "MyMedia") + ".video"
    private lazy var session: URLSession = {
      let config = URLSessionConfiguration.background(withIdentifier: Self.identifier)
      config.allowsCellularAccess = false
      config.sessionSendsLaunchEvents = true
      config.httpMaximumConnectionsPerHost = 2
      return URLSession(configuration: config, delegate: self, delegateQueue: .main)
    }()
    private var continuations: [Int: CheckedContinuation<Void, Error>] = [:]
    private var restored: [Int: URLSessionTask] = [:]
    private var started = false
    private var restoring = false
    private var completion: (() -> Void)?

    func restore(completion: (() -> Void)? = nil) {
      if let completion { self.completion = completion }
      guard !started else { return }
      started = true
      restoring = true
      Task {
        let tasks = await session.allTasks
        for task in tasks where task.state == .running {
          restored[task.taskIdentifier] = task
        }
        restoring = false
        DownloadStore.shared?.resumeQueue()
      }
    }

    var ready: Bool {
      if !started { restore() }
      return !restoring && restored.isEmpty
    }

    func cancel(_ key: UUID) {
      for task in restored.values where task.taskDescription == key.uuidString { task.cancel() }
    }

    func fetch(_ request: URLRequest, key: UUID) async throws {
      try Task.checkCancellation()
      let task = session.downloadTask(with: request)
      task.taskDescription = key.uuidString
      try await withTaskCancellationHandler {
        try await withCheckedThrowingContinuation { continuation in
          continuations[task.taskIdentifier] = continuation
          task.resume()
        }
      } onCancel: {
        task.cancel()
      }
    }

    nonisolated func urlSession(
      _ session: URLSession, downloadTask task: URLSessionDownloadTask,
      didFinishDownloadingTo location: URL
    ) {
      // URLSession removes its temporary file as soon as this delegate returns.
      MainActor.assumeIsolated {
        let waiting = continuations.removeValue(forKey: task.taskIdentifier)
        do {
          guard let key = task.taskDescription.flatMap(UUID.init(uuidString:)),
            let store = DownloadStore.shared, let response = task.response,
            let row = try store.context.fetch(
              FetchDescriptor<OfflineCopy>(
                predicate: #Predicate { $0.key == key })
            ).first, row.queued,
            task.state != .canceling
          else { throw CancellationError() }
          _ = try DownloadStore.checkedResponse(response, status: 206)
          let data = try Data(contentsOf: location, options: .mappedIfSafe)
          guard let range = task.originalRequest?.value(forHTTPHeaderField: "Range"),
            let start = Int64(range.dropFirst(6).prefix { $0 != "-" }),
            range == "bytes=\(start)-\(start + Int64(data.count) - 1)"
          else { throw URLError(.badServerResponse) }
          try store.commitRange(row, bytes: data, response: response, offset: start)
          PhoneActions.shared.downloads(store)
          waiting?.resume()
        } catch { waiting?.resume(throwing: error) }
      }
    }

    nonisolated func urlSession(
      _ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?
    ) {
      MainActor.assumeIsolated {
        continuations.removeValue(forKey: task.taskIdentifier)?.resume(
          throwing: error ?? URLError(.badServerResponse))
        if restored.removeValue(forKey: task.taskIdentifier) != nil {
          DownloadStore.shared?.resumeQueue()
        }
      }
    }

    nonisolated func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
      Task { @MainActor in
        let done = completion
        completion = nil
        done?()
      }
    }
  }
#endif

extension DownloadStore {
  static func ranges(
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

  func commitRange(_ row: OfflineCopy, bytes: Data, response: URLResponse, offset: Int64? = nil)
    throws
  {
    let start = offset ?? row.received
    let http = try Self.checkedResponse(response, status: 206)
    let size = row.size
    guard !bytes.isEmpty, row.received >= 0, start >= row.received, size - start >= bytes.count
    else {
      throw URLError(.badServerResponse)
    }
    let end = start + Int64(bytes.count)
    guard http.value(forHTTPHeaderField: "ETag") == row.tag,
      http.value(forHTTPHeaderField: "Content-Range") == "bytes \(start)-\(end - 1)/\(size)"
    else { throw URLError(.badServerResponse) }
    let file = try row.file(in: directory)
    let disk = try file.resourceValues(forKeys: [
      .fileSizeKey, .isSymbolicLinkKey, .isRegularFileKey,
    ])
    guard disk.isRegularFile == true, disk.isSymbolicLink != true,
      Int64(disk.fileSize ?? -1) >= row.received
    else { throw URLError(.badURL) }
    let handle = try FileHandle(forWritingTo: file)
    defer { try? handle.close() }
    try handle.seek(toOffset: UInt64(start))
    try handle.write(contentsOf: bytes)
    try handle.synchronize()
    // Completed requests can arrive out of order. Never publish a gap as playable data.
    completedRanges[row.key, default: [:]][start] = end
    var cursor = row.received
    while let next = completedRanges[row.key]?.removeValue(forKey: cursor) { cursor = next }
    if cursor == size { try handle.truncate(atOffset: UInt64(size)) }
    row.received = cursor
    if row.ready { completedRanges[row.key] = nil }
    #if os(macOS)
      updateDock(row)
    #endif
    if row.ready { row.queued = false }
    try context.save()
  }
}
