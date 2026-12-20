import Connect
import Foundation
import Observation
import SwiftData
import SwiftProtobuf

#if os(macOS)
  import AppKit

  private final class DownloadTile: NSView {
    var percent = -1
    override func draw(_ dirtyRect: NSRect) {
      NSApp.applicationIconImage.draw(in: bounds)
      guard percent >= 0 else { return }
      let track = NSRect(
        x: bounds.width * 0.11, y: bounds.height * 0.1,
        width: bounds.width * 0.78, height: bounds.height * 0.09)
      NSColor.black.withAlphaComponent(0.82).setFill()
      NSBezierPath(roundedRect: track, xRadius: 6, yRadius: 6).fill()
      var fill = track.insetBy(dx: 2, dy: 2)
      fill.size.width *= CGFloat(percent) / 100
      NSColor.systemMint.setFill()
      NSBezierPath(roundedRect: fill, xRadius: 4, yRadius: 4).fill()
    }
  }
#endif

@Model
final class OfflineCopy {
  #Index<OfflineCopy>([\.server, \.item], [\.server, \.title])
  @Attribute(.unique) var key: UUID
  var server: String
  var item: String
  var title: String
  var suffix: String
  var tag = ""
  var size: Int64 = 0
  var received: Int64 = 0
  var queued = false
  var problem = ""
  var metadata = Data()
  var playback = Data()
  var skipSnapshot: Data?
  // Server-confirmed alternate file IDs and revisions for this particular cut.
  var alternateVersions: Data?
  @Attribute(.externalStorage) var poster: Data?
  var clip: Clip? { try? Clip(serializedBytes: metadata) }
  var info: SessionInfo? { try? SessionInfo(serializedBytes: playback) }
  var watched = false
  var position = 0.0
  var duration = 0.0
  var ready: Bool { size > 0 && received == size }

  init(server: String, clip: Clip) {
    key = UUID()
    self.server = server
    metadata = (try? clip.serializedData()) ?? Data()
    item = clip.id
    title = clip.display
    suffix = URL(fileURLWithPath: clip.path).pathExtension.lowercased()
  }

  func file(in directory: URL) throws -> URL {
    var formats = ["mov", "mp4", "m4v"]
    formats += [
      "mkv", "avi", "webm", "ts", "m2ts", "mpg", "mpeg", "flv", "wmv", "iso", "m2v", "vob",
    ]
    guard formats.contains(suffix) else { throw URLError(.unsupportedURL) }
    return directory.appending(path: key.uuidString + "." + suffix)
  }
}

@MainActor @Observable
final class DownloadStore {
  static let shared = try? DownloadStore(
    directory: URL.applicationSupportDirectory.appending(path: "MyMediaDownloads"))
  let directory: URL
  let context: ModelContext
  private let chunk: Int64
  private var waiting = Set<String>()
  private var task: Task<Void, Never>?
  var playing = [UUID: Int]()
  var active: UUID?
  var message = ""
  var revision = 0
  var bytesPerSecond = 0.0

  init(directory: URL, chunk: Int64 = 4 << 20) throws {
    guard chunk > 0 else { throw URLError(.badURL) }
    self.directory = directory
    self.chunk = chunk
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    var folder = directory
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    try folder.setResourceValues(values)
    let config = ModelConfiguration(
      url: directory.appending(path: "downloads.store"), cloudKitDatabase: .none)
    let container = try ModelContainer(for: OfflineCopy.self, configurations: config)
    context = ModelContext(container)
    context.autosaveEnabled = false
  }

  func rows(_ server: String, search: String = "", offset: Int = 0, lookAhead: Bool = false) throws
    -> [OfflineCopy]
  {
    var request = FetchDescriptor<OfflineCopy>(
      predicate: #Predicate {
        $0.server == server && (search.isEmpty || $0.title.localizedStandardContains(search))
      }, sortBy: [SortDescriptor(\.title), SortDescriptor(\.item)])
    request.fetchLimit = lookAhead ? 51 : 50
    request.fetchOffset = offset
    return try context.fetch(request)
  }

  func lookup(_ server: String, item: String) throws -> OfflineCopy? {
    var request = FetchDescriptor<OfflineCopy>(
      predicate: #Predicate {
        $0.server == server && $0.item == item
      })
    request.fetchLimit = 1
    return try context.fetch(request).first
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
    guard active != row.key && playing[row.key] == nil else {
      throw URLError(.resourceUnavailable)
    }
    let file = try row.file(in: directory)
    if FileManager.default.fileExists(atPath: file.path) {
      try FileManager.default.removeItem(at: file)
    }
    try removeCompanions(row)
    context.delete(row)
    try context.save()
    revision += 1
  }

  func pause(_ row: OfflineCopy) {
    row.queued = false
    row.problem = ""
    if row.key == active { task?.cancel() }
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
    for clip in clips where clip.playable {
      do {
        let row = try entry(server, clip: clip)
        if !row.ready || localFile(row) == nil {
          row.problem = ""
          row.queued = true
        }
      } catch { skipped += 1 }
    }
    message = skipped == 0 ? "" : "已跳过 \(skipped) 个不兼容版本"
    persist()
    resumeQueue()
  }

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

  func retryLater(_ server: String, delay: Duration = .seconds(30)) {
    guard waiting.insert(server).inserted else { return }
    Task { [weak self] in
      try? await Task.sleep(for: delay)
      self?.waiting.remove(server)
      self?.resumeQueue()
    }
  }

  #if os(macOS)
    private func updateDock(_ row: OfflineCopy? = nil) {
      guard self === Self.shared, let app = NSApp else { return }
      let dock = app.dockTile
      if let row {
        guard let tile = dock.contentView as? DownloadTile, row.size > 0 else { return }
        let percent = Int(Double(row.received) / Double(row.size) * 100)
        guard tile.percent != percent else { return }
        tile.percent = percent
      } else {
        let query = FetchDescriptor<OfflineCopy>(predicate: #Predicate { $0.queued == true })
        let count = (try? context.fetchCount(query)) ?? 0
        dock.badgeLabel = count > 0 ? String(count) : nil
        if count == 0 {
          dock.contentView = nil
        } else if dock.contentView == nil {
          dock.contentView = DownloadTile(frame: NSRect(origin: .zero, size: dock.size))
        } else if active == nil {
          (dock.contentView as? DownloadTile)?.percent = -1
        }
      }
      dock.display()
    }
  #endif

  func resumeQueue() {
    #if os(macOS)
      updateDock()
    #endif
    guard active == nil else { return }
    let blocked = Array(waiting)
    var request = FetchDescriptor<OfflineCopy>(
      predicate: #Predicate { $0.queued == true && !blocked.contains($0.server) },
      sortBy: [SortDescriptor(\.title), SortDescriptor(\.item)])
    request.fetchLimit = 1
    guard let row = try? context.fetch(request).first else { return }
    row.problem = ""
    active = row.key
    bytesPerSecond = 0
    task = Task {
      var retry = false
      defer {
        active = nil
        task = nil
        if !Task.isCancelled { row.queued = retry }
        persist()
        resumeQueue()
      }
      do {
        try Task.checkCancellation()
        // Previous versions could persist the last chunk before clearing queued.
        if localFile(row) == nil {
          try await Self.renewingSession { try await self.transfer(row) }
        }
      } catch  where !Task.isCancelled && Self.transient(error) {
        retry = true
        row.problem = "连接中断，30 秒后自动重试。"
        retryLater(row.server)
      } catch {
        row.problem = Task.isCancelled ? "" : "下载中断，请检查连接、可用空间和版本兼容性。"
      }
    }
  }

  func transfer(_ row: OfflineCopy, limit: Int = .max) async throws {
    let client = PlaybackClient(address: row.server)
    let engine = "mpv"
    let info = try await client.start(row.item, engine: engine, mode: "direct", download: true)
    defer { Task { await client.close(info.session) } }
    let url = try client.mediaURL(info)
    var request = URLRequest(url: url)
    request.httpMethod = "HEAD"
    let (_, response) = try await URLSession.shared.data(for: request)
    let head = try Self.checkedResponse(response, status: 200)
    guard let tag = head.value(forHTTPHeaderField: "ETag"), tag.hasPrefix("\""),
      tag.hasSuffix("\""),
      head.expectedContentLength > 0
    else { throw URLError(.badServerResponse) }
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
      row.received = 0
      row.tag = tag
      row.skipSnapshot = nil
      row.alternateVersions = nil
      row.size = size
      row.position = info.position
      row.duration = info.duration
      row.watched = false
      try context.save()
    }
    if let free = available, free < size - row.received { throw URLError(.cannotWriteToFile) }
    try await companions(row, info: info, url: url)
    try await writeChunks(row, file: file, url: url, limit: limit)
  }

  private func writeChunks(_ row: OfflineCopy, file: URL, url: URL, limit: Int) async throws {
    let size = row.size
    let tag = row.tag
    let handle = try FileHandle(forWritingTo: file)
    defer { try? handle.close() }
    try handle.truncate(atOffset: UInt64(row.received))
    try handle.seekToEnd()
    let began = Date()
    let initial = row.received
    var remaining = limit
    while row.received < size && remaining > 0 {
      try Task.checkCancellation()
      let end = row.received + min(size - row.received, chunk) - 1
      var part = URLRequest(url: url)
      part.setValue(tag, forHTTPHeaderField: "If-Match")
      part.setValue("bytes=\(row.received)-\(end)", forHTTPHeaderField: "Range")
      let (bytes, reply) = try await URLSession.shared.data(for: part)
      let http = try Self.checkedResponse(reply, status: 206)
      guard http.value(forHTTPHeaderField: "ETag") == tag,
        http.value(forHTTPHeaderField: "Content-Range") == "bytes \(row.received)-\(end)/\(size)",
        bytes.count == end - row.received + 1
      else { throw URLError(.badServerResponse) }
      try Task.checkCancellation()
      try handle.write(contentsOf: bytes)
      try handle.synchronize()
      row.received = end + 1
      #if os(macOS)
        updateDock(row)
      #endif
      // Persist the final offset and queue completion in one transaction.
      if row.ready { row.queued = false }
      try context.save()
      bytesPerSecond = Double(row.received - initial) / max(0.001, Date().timeIntervalSince(began))

      remaining -= 1
    }
  }

}
