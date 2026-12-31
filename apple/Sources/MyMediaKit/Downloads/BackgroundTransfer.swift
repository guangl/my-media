import Foundation
import MediaTransferCore

#if os(iOS)
  import SwiftData
  import UIKit

  // Both sessions share range validation. Only the main actor commits offsets in SwiftData.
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
    private lazy var immediate: URLSession = {
      let config = URLSessionConfiguration.ephemeral
      config.allowsCellularAccess = false
      config.httpMaximumConnectionsPerHost = 4
      config.timeoutIntervalForRequest = 15
      return URLSession(configuration: config, delegate: self, delegateQueue: .main)
    }()
    // Task numbers are only unique within their own session.
    private struct RequestID: Hashable {
      let session: ObjectIdentifier
      let number: Int

      init(_ session: URLSession, _ task: URLSessionTask) {
        self.session = ObjectIdentifier(session)
        number = task.taskIdentifier
      }
    }
    private var continuations: [RequestID: CheckedContinuation<Void, Error>] = [:]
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

    private func fetch(_ request: URLRequest, key: UUID, foreground: Bool) async throws {
      try Task.checkCancellation()
      let source = foreground ? immediate : session
      let task = source.downloadTask(with: request)
      let id = RequestID(source, task)
      task.taskDescription = key.uuidString
      if foreground { task.priority = URLSessionTask.highPriority }
      try await withTaskCancellationHandler {
        try await withCheckedThrowingContinuation { continuation in
          continuations[id] = continuation
          task.resume()
        }
      } onCancel: {
        task.cancel()
      }
    }

    nonisolated func urlSession(
      _ session: URLSession, taskIsWaitingForConnectivity task: URLSessionTask
    ) {
      MainActor.assumeIsolated {
        guard let key = task.taskDescription.flatMap(UUID.init(uuidString:)) else { return }
        DownloadStore.shared?.waitingForNetwork(key)
      }
    }

    nonisolated func urlSession(
      _ session: URLSession, downloadTask task: URLSessionDownloadTask,
      didWriteData bytesWritten: Int64, totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64
    ) {
      MainActor.assumeIsolated {
        guard continuations[RequestID(session, task)] != nil,
          let key = task.taskDescription.flatMap(UUID.init(uuidString:)),
          (task.response as? HTTPURLResponse)?.statusCode == 206
        else { return }
        DownloadStore.shared?.reportBytes(bytesWritten, key: key)
      }
    }

    nonisolated func urlSession(
      _ session: URLSession, downloadTask task: URLSessionDownloadTask,
      didFinishDownloadingTo location: URL
    ) {
      // URLSession removes its temporary file as soon as this delegate returns.
      MainActor.assumeIsolated {
        let waiting = continuations.removeValue(forKey: RequestID(session, task))
        do {
          guard let key = task.taskDescription.flatMap(UUID.init(uuidString:)),
            let store = DownloadStore.shared, let response = task.response,
            let row = try store.context.fetch(
              FetchDescriptor<OfflineCopy>(
                predicate: #Predicate { $0.key == key })
            ).first, row.queued,
            task.state != .canceling
          else { throw CancellationError() }
          _ = try MediaTransfer.checkedResponse(response, status: 206)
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
        continuations.removeValue(forKey: RequestID(session, task))?.resume(
          throwing: error ?? URLError(.badServerResponse))
        if session === self.session, restored.removeValue(forKey: task.taskIdentifier) != nil {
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

  extension BackgroundTransfer {
    private func fetch(_ parts: [URLRequest], key: UUID, foreground: Bool) async throws {
      try await withThrowingTaskGroup(of: Void.self) { group in
        for request in parts {
          group.addTask {
            try await self.fetch(request, key: key, foreground: foreground)
          }
        }
        for try await _ in group {}
      }
    }

    // Give the active app a small first checkpoint and two in-flight ranges.
    // On suspension, hand the unverified suffix to the persistent URLSession.
    func transfer(
      _ row: OfflineCopy, url: URL, limit: Int, reset: () -> Void
    ) async throws {
      if UIApplication.shared.applicationState == .active {
        let foreground = Task {
          var left = limit
          var block: Int64 = 1 << 20
          while row.received < row.size && left > 0 {
            try Task.checkCancellation()
            let parts = MediaTransfer.ranges(
              url: url, tag: row.tag, remaining: (row.received, row.size),
              block: block, limit: min(2, left))
            try await fetch(parts, key: row.key, foreground: true)
            left -= parts.count
            block = 8 << 20
          }
        }
        let center = NotificationCenter.default
        let token = center.addObserver(
          forName: UIApplication.willResignActiveNotification, object: nil, queue: .main
        ) { _ in foreground.cancel() }
        defer { center.removeObserver(token) }
        do {
          try await withTaskCancellationHandler {
            try await foreground.value
          } onCancel: {
            foreground.cancel()
          }
          return
        } catch {
          try Task.checkCancellation()
          guard foreground.isCancelled || DownloadStore.transient(error) else { throw error }
          reset()
        }
      }
      try Task.checkCancellation()
      let parts = MediaTransfer.ranges(
        url: url, tag: row.tag, remaining: (row.received, row.size),
        block: max(32 << 20, row.size / 120), limit: min(128, limit))
      try await fetch(parts, key: row.key, foreground: false)
    }
  }
#endif

extension DownloadStore {
  func commitRange(_ row: OfflineCopy, bytes: Data, response: URLResponse, offset: Int64? = nil)
    throws
  {
    let start = offset ?? row.received
    let size = row.size
    let end = try MediaTransfer.validatedEnd(
      response: response, tag: row.tag, remaining: (row.received, size), start: start,
      count: bytes.count)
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
    if row.ready { revision += 1 }
  }
}

enum DownloadPhase: String {
  case preparing = "服务器准备中"
  case companions = "正在保存字幕和资料"
  case downloading = "正在下载"
  case network = "等待 Wi-Fi"
  case waiting = "等待下载"
  case paused = "已暂停"
  case failed = "下载失败"
  case retrying = "等待重试"
}

// Background ranges can finish out of order. These estimates are presentation only.
// Only commitRange may advance the verified, resumable offset in SwiftData.
struct DownloadProgress {
  private(set) var received: Int64
  let size: Int64
  private var samples: [(time: TimeInterval, bytes: Int64)] = []
  private var published = -Double.infinity
  private var lastByte = -Double.infinity
  private(set) var rate = 0.0
  private(set) var shouldDisplay = false
  private(set) var shouldPublish = false

  init(received: Int64, size: Int64) {
    self.received = received
    self.size = size
  }

  // The first packet starts the clock. Session setup, server remux and idle time
  // in a suspended application must not dilute the current transfer rate.
  mutating func add(_ count: Int64, now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
    shouldDisplay = false
    shouldPublish = false
    guard count > 0, received < size else { return }
    received += min(count, size - received)
    if now - lastByte > 4 {
      samples.removeAll(keepingCapacity: true)
      rate = 0
    }
    lastByte = now
    guard now - (samples.last?.time ?? -.infinity) >= 0.2 || received == size else { return }
    shouldDisplay = true
    shouldPublish = now - published >= 2 || received == size
    if shouldPublish { published = now }
    samples.removeAll { now - $0.time > 3 }
    if let first = samples.first, now - first.time >= 0.5 {
      rate = Double(received - first.bytes) / (now - first.time)
    } else {
      rate = 0
    }
    samples.append((now, received))
  }

  func currentRate(now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> Double {
    now - lastByte > 4 ? 0 : rate
  }
}
