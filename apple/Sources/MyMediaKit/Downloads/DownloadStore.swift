import Foundation
import MediaTransferCore
import Observation
import SwiftData
import SwiftProtobuf

@MainActor @Observable
final class DownloadStore {
  static let shared = try? DownloadStore(
    directory: URL.applicationSupportDirectory.appending(path: "MyMediaDownloads"))
  let directory: URL
  let context: ModelContext
  private let chunk: Int64
  private var waiting = Set<String>()
  @ObservationIgnored private var pausedSessions:
    [UUID: (info: SessionInfo, expiry: Task<Void, Never>)] = [:]
  private var transfers: [UUID: Task<Void, Never>] = [:]
  var completedRanges: [UUID: [Int64: Int64]] = [:]
  private var phases: [UUID: DownloadPhase] = [:]
  @ObservationIgnored private var progress: [UUID: DownloadProgress] = [:]
  private var displayed: [UUID: DownloadProgress] = [:]
  private var speeds: [UUID: Double] = [:]
  func running(_ row: OfflineCopy) -> Bool { active == row.key || transfers[row.key] != nil }
  func speed(_ row: OfflineCopy) -> Double {
    displayed[row.key]?.currentRate() ?? speeds[row.key] ?? bytesPerSecond
  }
  func phase(_ row: OfflineCopy) -> DownloadPhase {
    if !row.queued { return row.problem.isEmpty ? .paused : .failed }
    if let phase = phases[row.key] { return phase }
    if running(row) { return row.size > 0 ? .downloading : .preparing }
    return row.problem.isEmpty ? .waiting : .retrying
  }

  func displayedBytes(_ row: OfflineCopy) -> Int64 {
    max(row.received, displayed[row.key]?.received ?? 0)
  }

  func reportBytes(_ count: Int64, key: UUID) {
    guard var sample = progress[key] else { return }
    if phases[key] != .downloading { phases[key] = .downloading }
    sample.add(count)
    progress[key] = sample
    if sample.shouldDisplay { displayed[key] = sample }
    if sample.shouldPublish { PhoneActions.shared.downloads(self) }
  }

  func waitingForNetwork(_ key: UUID) {
    guard progress[key] != nil else { return }
    phases[key] = .network
    speeds[key] = 0
    PhoneActions.shared.downloads(self)
  }

  func prioritize(_ row: OfflineCopy) {
    guard row.queued, !running(row) else { return }
    row.priority = Date().timeIntervalSince1970
    persist()
    resumeQueue()
  }
  var playing = [UUID: Int]()
  var active: UUID?
  var message = ""
  var revision = 0
  var bytesPerSecond = 0.0

  init(directory: URL, chunk: Int64 = 4 << 20, configuration: ModelConfiguration? = nil) throws {
    guard chunk > 0 else { throw URLError(.badURL) }
    self.directory = directory
    self.chunk = chunk
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    var folder = directory
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    try folder.setResourceValues(values)
    let config =
      configuration
      ?? ModelConfiguration(
        url: directory.appending(path: "downloads.store"), cloudKitDatabase: .none)
    let container = try ModelContainer(for: OfflineCopy.self, configurations: config)
    context = ModelContext(container)
    context.autosaveEnabled = false
  }

  func entry(_ server: String, clip: Clip) throws -> OfflineCopy {
    if let existing = try lookup(server, item: clip.id) { return existing }
    let row = OfflineCopy(server: server, clip: clip)
    _ = try row.file(in: directory)
    context.insert(row)
    try context.save()
    revision += 1
    return row
  }

  func remove(_ row: OfflineCopy) throws {
    guard !running(row) && playing[row.key] == nil else {
      throw URLError(.resourceUnavailable)
    }
    let file = try row.file(in: directory)
    if FileManager.default.fileExists(atPath: file.path) {
      try FileManager.default.removeItem(at: file)
    }
    if let previous = row.previousContainer(in: directory),
      FileManager.default.fileExists(atPath: previous.path)
    {
      try FileManager.default.removeItem(at: previous)
    }
    try removeCompanions(row)
    if let info = takePausedSession(row.key) {
      let client = PlaybackClient(address: row.server)
      Task { await client.close(info.session) }
    }
    completedRanges[row.key] = nil
    context.delete(row)
    try context.save()
    revision += 1
  }

  func cancelDownload(_ row: OfflineCopy) async {
    let task = transfers[row.key]
    pause(row)
    await task?.value
    guard row.modelContext != nil, !row.queued, !row.ready else { return }
    do { try remove(row) } catch { message = "无法移除未完成的下载" }
  }

  func pause(_ row: OfflineCopy) {
    row.queued = false
    row.problem = ""
    transfers[row.key]?.cancel()
    PhoneActions.shared.downloads(self)
    #if os(iOS)
      if self === Self.shared { BackgroundTransfer.shared.cancel(row.key) }
    #endif
    persist()
    #if os(macOS)
      updateDock()
    #endif
  }

  func persist() {
    do { try context.save() } catch { message = "无法保存下载状态" }
    revision += 1
  }

  func enqueue(_ clips: [Clip], server: String) {
    var skipped = 0
    var added = false
    for clip in clips where clip.playable {
      do {
        let row = try entry(server, clip: clip)
        guard !row.queued, !isDownloaded(row) else { continue }
        row.problem = ""
        row.queued = true
        added = true
      } catch { skipped += 1 }
    }
    message = skipped == 0 ? "" : "已跳过 \(skipped) 个不兼容版本"
    guard added else { return }
    persist()
    resumeQueue()
  }

  func retryLater(_ server: String, delay: Duration = .seconds(30)) {
    guard waiting.insert(server).inserted else { return }
    Task { [weak self] in
      try? await Task.sleep(for: delay)
      self?.waiting.remove(server)
      self?.resumeQueue()
    }
  }

  func resumeQueue() {
    #if os(iOS)
      defer { PhoneActions.shared.downloads(self) }
    #endif
    #if os(macOS)
      updateDock()
    #endif
    #if os(iOS)
      if self === Self.shared && !BackgroundTransfer.shared.ready { return }
      let capacity = 2
    #else
      let capacity = 1
    #endif
    guard transfers.count < capacity else { return }
    let blocked = Array(waiting)
    var request = FetchDescriptor<OfflineCopy>(
      predicate: #Predicate { $0.queued == true && !blocked.contains($0.server) },
      sortBy: [
        SortDescriptor(\.priority, order: .reverse), SortDescriptor(\.title),
        SortDescriptor(\.item),
      ])
    request.fetchLimit = capacity
    guard let pending = try? context.fetch(request) else { return }
    for row in pending where !running(row) && transfers.count < capacity {
      launch(row)
    }
  }

  private func launch(_ row: OfflineCopy) {
    if !row.problem.isEmpty {
      row.problem = ""
      revision += 1
    }
    if active == nil { active = row.key }
    speeds[row.key] = 0
    transfers[row.key] = Task {
      var retry = false
      defer {
        transfers[row.key] = nil
        speeds[row.key] = nil
        active = transfers.keys.first
        if !retry { row.priority = 0 }
        if !Task.isCancelled { row.queued = retry }
        persist()
        resumeQueue()
      }
      do {
        try Task.checkCancellation()
        // Previous versions could persist the last chunk before clearing queued.
        if !isDownloaded(row) {
          try await MediaTransfer.renewingSession { try await self.transfer(row) }
        }
        await refreshCopy(row.server, item: row.item)
      } catch  where !Task.isCancelled && Self.transient(error) {
        retry = true
        row.problem =
          Self.conversionBusy(error)
          ? "兼容转换繁忙，30 秒后自动重试。" : "连接中断，30 秒后自动重试。"
        retryLater(row.server)
      } catch {
        row.problem = Task.isCancelled ? "" : Self.failureMessage(error)
      }
    }
  }

}

extension DownloadStore {
  // A fresh Apple download can require a full remux before the first range is available.
  // Keep the prepared URL in memory briefly while the user pauses, never in SwiftData.
  private func keepPausedSession(_ info: SessionInfo, key: UUID, client: PlaybackClient) {
    let expiry = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(60)) } catch { return }
      guard !Task.isCancelled else { return }
      self?.pausedSessions[key] = nil
      await client.close(info.session)
    }
    pausedSessions[key] = (info, expiry)
  }

  private func takePausedSession(_ key: UUID) -> SessionInfo? {
    let paused = pausedSessions.removeValue(forKey: key)
    paused?.expiry.cancel()
    return paused?.info
  }

  func transfer(_ row: OfflineCopy, limit: Int = .max) async throws {
    phases[row.key] = .preparing
    defer {
      phases[row.key] = nil
      progress[row.key] = nil
      displayed[row.key] = nil
    }
    let client = PlaybackClient(address: row.server)
    let info: SessionInfo
    if let paused = takePausedSession(row.key) {
      info = paused
    } else {
      info = try await client.start(row.item, engine: "apple", mode: "auto", download: true)
    }
    var prepared = false
    defer {
      if Task.isCancelled && prepared && !row.ready {
        keepPausedSession(info, key: row.key, client: client)
      } else {
        Task { await client.close(info.session) }
      }
    }
    let url = try client.mediaURL(info)
    try await prepareTransfer(row, info: info, url: url)
    if row.info?.session != info.session {
      phases[row.key] = .companions
      PhoneActions.shared.downloads(self)
      try await companions(row, info: info, url: url)
    }
    prepared = true
    phases[row.key] = .downloading
    PhoneActions.shared.downloads(self)
    try await writeChunks(row, url: url, limit: limit)
    if localFile(row) != nil, let previous = row.previousContainer(in: directory) {
      try? FileManager.default.removeItem(at: previous)
    }
  }

  private func prepareTransfer(_ row: OfflineCopy, info: SessionInfo, url: URL) async throws {
    var request = URLRequest(url: url)
    request.httpMethod = "HEAD"
    let (_, response) = try await URLSession.shared.data(for: request)
    let head = try MediaTransfer.checkedResponse(response, status: 200)
    guard let tag = head.value(forHTTPHeaderField: "ETag"), tag.hasPrefix("\""),
      tag.hasSuffix("\""),
      head.expectedContentLength > 0
    else { throw URLError(.badServerResponse) }
    if info.url.hasSuffix("/compatible.mp4") { row.suffix = "mp4" }
    let size = head.expectedContentLength
    let file = try row.file(in: directory)
    let disk = try? file.resourceValues(forKeys: [
      .fileSizeKey, .isSymbolicLinkKey, .isRegularFileKey,
    ])
    guard disk?.isSymbolicLink != true, disk?.isRegularFile != false else {
      throw URLError(.badURL)
    }
    let present = Int64(disk?.fileSize ?? 0)
    try Task.checkCancellation()
    if tag != row.tag || row.size != size || present < row.received || row.received > size
      || disk == nil
    {
      try Data().write(to: file, options: .atomic)
      row.restartTransfer(tag: tag, size: size, info: info)
      try context.save()
      revision += 1
    }
    if let free = available, free < size - row.received { throw URLError(.cannotWriteToFile) }
  }

  private func writeChunks(_ row: OfflineCopy, url: URL, limit: Int) async throws {
    let size = row.size
    completedRanges[row.key] = nil
    defer { completedRanges[row.key] = nil }
    let tag = row.tag
    #if os(iOS)
      if self === Self.shared {
        progress[row.key] = DownloadProgress(received: row.received, size: size)
        try await BackgroundTransfer.shared.transfer(row, url: url, limit: limit) {
          self.completedRanges[row.key] = nil
          self.progress[row.key] = DownloadProgress(received: row.received, size: size)
          self.displayed[row.key] = nil
        }
        return
      }
    #endif
    let began = Date()
    let initial = row.received
    var remaining = limit
    while row.received < size && remaining > 0 {
      try Task.checkCancellation()
      let parts = MediaTransfer.ranges(
        url: url, tag: tag, remaining: (row.received, size), block: chunk, limit: 1)
      guard let part = parts.first else { throw URLError(.badURL) }
      try await foregroundPart(part, row: row)
      bytesPerSecond = Double(row.received - initial) / max(0.001, Date().timeIntervalSince(began))
      speeds[row.key] = bytesPerSecond
      remaining -= 1
    }
  }

  private func foregroundPart(_ part: URLRequest, row: OfflineCopy) async throws {
    let (bytes, reply) = try await URLSession.shared.data(for: part)
    try Task.checkCancellation()
    _ = try MediaTransfer.checkedResponse(reply, status: 206)
    guard
      part.value(forHTTPHeaderField: "Range")
        == "bytes=\(row.received)-\(row.received + Int64(bytes.count) - 1)"
    else { throw URLError(.badServerResponse) }
    try commitRange(row, bytes: bytes, response: reply)
  }
}
