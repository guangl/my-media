import Foundation
import ImageIO
import SwiftData
import SwiftProtobuf

typealias LibraryDelta = Mymedia_V1_LibraryChangesResponse

@Model final class MirroredItem {
  #Index<MirroredItem>([\.server, \.item], [\.server, \.title])
  var server: String
  var item: String
  var title: String
  var terms: String
  var payload: Data
  init(_ server: String, _ clip: Clip, bytes: Data) {
    self.server = server
    item = clip.id
    title = clip.display
    terms =
      ([clip.display, clip.series, clip.libraryName, clip.path, clip.externalID]
      + clip.fields.map(\.value)).joined(separator: "\n")
    payload = bytes
  }
  var size: Int { terms.utf8.count + title.utf8.count + payload.count }
}

extension Clip {
  var offlineImages: Set<String> {
    Set(
      [thumbnail, detail("backdrop")].filter {
        $0.hasPrefix("/images/") || $0.hasPrefix("https://image.tmdb.org/t/p/w500/")
      })
  }
}

@Model final class MirrorImage {
  #Index<MirrorImage>([\.server, \.path], [\.server, \.retry])
  var server: String
  var path: String
  var references: Int
  var retry: Date
  @Attribute(.externalStorage) var bytes: Data?

  init(server: String, path: String, references: Int) {
    self.server = server
    self.path = path
    self.references = references
    retry = .distantPast
  }

  static func decode(_ data: Data) -> CGImage? {
    guard data.count <= 8 << 20, let source = CGImageSourceCreateWithData(data as CFData, nil)
    else { return nil }
    return CGImageSourceCreateThumbnailAtIndex(
      source, 0,
      [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceThumbnailMaxPixelSize: 1280,
        kCGImageSourceCreateThumbnailWithTransform: true,
      ] as CFDictionary)
  }
}

@Model final class MirrorCheckpoint {
  @Attribute(.unique) var server: String
  var cursor = ""
  var imageBytes = 0
  var imageCount = 0
  var indexedImages = false
  var count = 0
  var size = 0
  init(_ server: String) { self.server = server }
}

struct MirrorStatus: Equatable, Sendable {
  let cursor: String
  let count: Int
  let size: Int
  let imageBytes: Int
  let imageCount: Int
}

actor LibraryMirror {
  static let shared = try? LibraryMirror(
    directory: URL.applicationSupportDirectory.appending(path: "LibraryMirror"))
  nonisolated private let directory: URL
  private let context: ModelContext
  private var active = Set<String>()
  private var generation = [String: Int]()

  init(directory: URL) throws {
    self.directory = directory
    var folder = directory
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    var flags = URLResourceValues()
    flags.isExcludedFromBackup = true
    try folder.setResourceValues(flags)
    let config = ModelConfiguration(
      url: folder.appending(path: "catalog.store"), cloudKitDatabase: .none)
    let container = try ModelContainer(
      for: MirroredItem.self, MirrorCheckpoint.self, MirrorImage.self, configurations: config)
    context = ModelContext(container)
    context.autosaveEnabled = false
  }

  private func checkpoint(_ server: String) throws -> MirrorCheckpoint {
    var query = FetchDescriptor<MirrorCheckpoint>(predicate: #Predicate { $0.server == server })
    query.fetchLimit = 1
    return try context.fetch(query).first ?? MirrorCheckpoint(server)
  }

  func status(_ server: String) throws -> MirrorStatus {
    let state = try checkpoint(server)
    return MirrorStatus(
      cursor: state.cursor, count: state.count, size: state.size, imageBytes: state.imageBytes,
      imageCount: state.imageCount)
  }

  func page(_ server: String, query: String, offset: Int) throws -> [Clip] {
    var request = FetchDescriptor<MirroredItem>(
      predicate: #Predicate {
        $0.server == server && (query.isEmpty || $0.terms.localizedStandardContains(query))
      }, sortBy: [SortDescriptor(\.title), SortDescriptor(\.item)])
    request.fetchOffset = max(0, offset)
    request.fetchLimit = 51
    return try context.fetch(request).map { try Clip(serializedBytes: $0.payload) }
  }

  func clear(_ server: String) throws {
    generation[server, default: 0] += 1
    try context.delete(model: MirroredItem.self, where: #Predicate { $0.server == server })
    try context.delete(model: MirrorImage.self, where: #Predicate { $0.server == server })
    try context.delete(model: MirrorCheckpoint.self, where: #Predicate { $0.server == server })
    try context.save()
  }

  func apply(_ batch: LibraryDelta, server: String, limit: Int) throws {
    let ids = batch.items.map(\.id) + batch.removed
    guard !batch.cursor.isEmpty, ids.count <= 50, Set(ids).count == ids.count else {
      throw URLError(.badServerResponse)
    }
    let state = try checkpoint(server)
    let rows = try batch.items.map { try MirroredItem(server, $0, bytes: $0.serializedData()) }
    let old = try context.fetch(
      FetchDescriptor<MirroredItem>(
        predicate: #Predicate {
          $0.server == server && ids.contains($0.item)
        }))
    let size =
      (batch.reset ? 0 : state.size - old.reduce(0) { $0 + $1.size })
      + rows.reduce(0) { $0 + $1.size }
    guard size <= limit else { throw URLError(.dataLengthExceedsMaximum) }
    do {
      var changes: [String: Int] = [:]
      for clip in batch.items {
        for path in clip.offlineImages { changes[path, default: 0] += 1 }
      }
      if batch.reset {
        try context.delete(model: MirrorImage.self, where: #Predicate { $0.server == server })
        state.imageBytes = 0
        state.imageCount = 0
        try context.delete(model: MirroredItem.self, where: #Predicate { $0.server == server })
        state.count = 0
      } else {
        for row in old {
          for path in try Clip(serializedBytes: row.payload).offlineImages {
            changes[path, default: 0] -= 1
          }
          context.delete(row)
        }
        state.count -= old.count
      }
      try updateImages(state, references: changes)
      state.indexedImages = true
      for row in rows { context.insert(row) }
      if state.modelContext == nil { context.insert(state) }
      state.count += rows.count
      state.size = size
      state.cursor = batch.cursor
      try context.save()
    } catch {
      context.rollback()
      throw error
    }
  }

  private func updateImages(_ state: MirrorCheckpoint, references: [String: Int]) throws {
    let server = state.server
    var changes = references
    let paths = changes.keys.filter { changes[$0] != 0 }
    if !paths.isEmpty {
      let images = try context.fetch(
        FetchDescriptor<MirrorImage>(
          predicate: #Predicate { $0.server == server && paths.contains($0.path) }))
      for image in images {
        image.references += changes.removeValue(forKey: image.path) ?? 0
        if image.references <= 0 {
          if let bytes = image.bytes {
            state.imageBytes -= bytes.count
            state.imageCount -= 1
          }
          context.delete(image)
        }
      }
      for (path, count) in changes where count > 0 {
        context.insert(MirrorImage(server: server, path: path, references: count))
      }
    }
  }

  func image(_ server: String, path: String) throws -> Data? {
    var query = FetchDescriptor<MirrorImage>(
      predicate: #Predicate {
        $0.server == server && $0.path == path
      })
    query.fetchLimit = 1
    return try context.fetch(query).first?.bytes
  }

  private static func fetchImage(_ url: URL) async throws -> Data {
    let (file, response) = try await URLSession.shared.download(
      for: URLRequest(url: url, timeoutInterval: 8))
    defer { try? FileManager.default.removeItem(at: file) }
    guard (response as? HTTPURLResponse)?.statusCode == 200,
      let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= 8 << 20
    else { throw URLError(.badServerResponse) }
    return try Data(contentsOf: file)
  }

  // Cache artwork after committing metadata. Never advance a cursor for a network image request.
  func fillImages(
    _ server: String, limit: Int,
    fetch: @Sendable (URL) async throws -> Data = LibraryMirror.fetchImage
  ) async throws {
    let ticket = generation[server, default: 0]
    let now = Date()
    var query = FetchDescriptor<MirrorImage>(
      predicate: #Predicate { $0.server == server && $0.retry <= now },
      sortBy: [SortDescriptor(\.retry)])
    query.fetchLimit = 24
    let state = try checkpoint(server)
    guard state.imageBytes < limit else { return }
    for image in try context.fetch(query) {
      guard state.imageBytes < limit else { return }
      try Task.checkCancellation()
      let url =
        image.path.hasPrefix("/images/")
        ? URL(string: server)?.appending(path: image.path) : URL(string: image.path)
      guard let url else { continue }
      let data = try? await fetch(url)
      try Task.checkCancellation()
      guard generation[server, default: 0] == ticket else { throw CancellationError() }
      if let data, data.count <= limit - state.imageBytes, MirrorImage.decode(data) != nil {
        image.bytes = data
        image.retry = .distantFuture
        state.imageBytes += data.count
        state.imageCount += 1
      } else {
        image.retry = now.addingTimeInterval(3600)
      }
      do { try context.save() } catch {
        context.rollback()
        throw error
      }
    }
  }

  func sync(_ server: String, limit: Int, rebuild: Bool = false) async throws {
    let client = try StatusClient.client(server)
    try await sync(server, limit: limit, rebuild: rebuild) { cursor in
      var request = Mymedia_V1_LibraryChangesRequest()
      request.cursor = cursor
      return try await client.libraryChanges(request: request).result.get()
    }
  }

  func sync(
    _ server: String, limit: Int, rebuild: Bool = false,
    read: @Sendable (String) async throws -> LibraryDelta
  ) async throws {
    let ticket = generation[server, default: 0]
    while active.contains(server) {
      try await Task.sleep(for: .milliseconds(100))
    }
    active.insert(server)
    defer { active.remove(server) }
    guard generation[server, default: 0] == ticket else { throw CancellationError() }
    let state = try checkpoint(server)
    // Rebuild only replaces cached rows once the first snapshot batch passes validation.
    var cursor = rebuild || !state.indexedImages ? "" : state.cursor
    // The last snapshot page has more=false even if changes arrived during
    // the walk. Always read from its watermark before starting artwork.
    var checkingTail = false
    while true {
      try Task.checkCancellation()
      let delta = try await read(cursor)
      try Task.checkCancellation()
      guard generation[server, default: 0] == ticket else { throw CancellationError() }
      let advanced = delta.cursor != cursor
      guard !delta.cursor.isEmpty, !cursor.isEmpty || delta.reset,
        advanced || (!delta.more && delta.items.isEmpty && delta.removed.isEmpty && !delta.reset)
      else {
        throw URLError(.badServerResponse)
      }
      if advanced {
        try apply(delta, server: server, limit: limit)
      }
      if delta.reset { checkingTail = false }
      if !advanced || (!delta.more && checkingTail) {
        let capacity = UserDefaults.standard.integer(forKey: "mirrorImageMiB")
        try await fillImages(server, limit: (capacity > 0 ? capacity : 1024) << 20)
        return
      }
      if !delta.more { checkingTail = true }
      cursor = delta.cursor
    }
  }
}

extension LibraryMirror {
  nonisolated func allocatedBytes() async -> Int64 {
    let path = directory
    return await Task.detached(priority: .utility) { Self.measure(path) }.value
  }

  private static func measure(_ path: URL) -> Int64 {
    let keys: Set<URLResourceKey> = [.isRegularFileKey, .totalFileAllocatedSizeKey]
    guard
      let entries = FileManager.default.enumerator(
        at: path, includingPropertiesForKeys: Array(keys))
    else { return Int64(0) }
    var size: Int64 = 0
    for case let file as URL in entries {
      if let info = try? file.resourceValues(forKeys: keys), info.isRegularFile == true {
        size += Int64(info.totalFileAllocatedSize ?? 0)
      }
    }
    return size
  }

  func progress(_ server: String, item: String, watched: Bool, position: Double) throws {
    var query = FetchDescriptor<MirroredItem>(
      predicate: #Predicate { $0.server == server && $0.item == item })
    query.fetchLimit = 1
    guard let row = try context.fetch(query).first else { return }
    let state = try checkpoint(server)
    var clip = try Clip(serializedBytes: row.payload)
    clip.progress.watched = watched
    clip.progress.position = position
    let payload = try clip.serializedData()
    state.size += payload.count - row.payload.count
    row.payload = payload
    do { try context.save() } catch {
      context.rollback()
      throw error
    }
  }

}

extension LibraryMirror {
  func episodes(_ server: String, relativeTo clip: Clip) throws -> [Clip] {
    guard !clip.workKey.isEmpty, !clip.series.isEmpty else { return [] }
    let series = clip.series
    var request = FetchDescriptor<MirroredItem>(
      predicate: #Predicate {
        $0.server == server && $0.terms.contains(series)
      }, sortBy: [SortDescriptor(\.item)])
    request.fetchLimit = 100
    var result = [Clip]()
    while true {
      try Task.checkCancellation()
      let rows = try context.fetch(request)
      for row in rows {
        let entry = try Clip(serializedBytes: row.payload)
        if OfflineScope.series.includes(entry, relativeTo: clip) { result.append(entry) }
      }
      if rows.count < 100 { return result }
      request.fetchOffset = (request.fetchOffset ?? 0) + 100
    }
  }
}
