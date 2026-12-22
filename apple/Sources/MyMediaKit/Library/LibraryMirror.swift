import Foundation
import MyMediaUI
import SwiftData
import SwiftProtobuf

#if os(iOS)
  import CoreSpotlight
  import UniformTypeIdentifiers
#endif

actor LibraryMirror {
  static let shared = try? LibraryMirror(
    directory: URL.applicationSupportDirectory.appending(path: "LibraryMirror"))
  nonisolated let directory: URL
  let context: ModelContext
  private var active = Set<String>()
  private(set) var searchIndex: MirrorSearchIndex?
  private var buildingIndex = false
  private var searchGeneration = 0
  private var imageRevision = 0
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

  func cachedItem(_ server: String, id: String) throws -> Clip? {
    var request = FetchDescriptor<MirroredItem>(
      predicate: #Predicate {
        $0.server == server && $0.item == id
      })
    request.fetchLimit = 1
    guard let item = try context.fetch(request).first else { return nil }
    return try Clip(serializedBytes: item.payload)
  }

  #if os(iOS)
    private var indexing = false
    private var pendingIndex: (String, Bool)?

    func updateSpotlight(_ server: String, enabled: Bool) async {
      pendingIndex = (server, enabled)
      guard !indexing else { return }
      indexing = true
      defer { indexing = false }
      while let (address, include) = pendingIndex {
        pendingIndex = nil
        do {
          let key = "MyMedia.spotlight.snapshot"
          let version = include ? [address, try checkpoint(address).cursor] : []
          if UserDefaults.standard.stringArray(forKey: key) == version { continue }
          let index = CSSearchableIndex.default()
          UserDefaults.standard.removeObject(forKey: key)
          try await index.deleteSearchableItems(withDomainIdentifiers: ["MyMedia.Library"])
          if include {
            var offset = 0
            var seen = Set<String>()
            while pendingIndex == nil {
              try Task.checkCancellation()
              let clips = try page(address, query: "", offset: offset)
              let entries = clips.prefix(50).compactMap { clip -> CSSearchableItem? in
                let work = clip.workKey.isEmpty ? clip.id : clip.workKey
                guard seen.insert(clip.libraryID + "/" + work).inserted else { return nil }
                let fields = CSSearchableItemAttributeSet(contentType: .movie)
                fields.title = clip.series.isEmpty ? clip.title : clip.series
                fields.contentDescription = String(clip.summary.prefix(240))
                fields.keywords = [clip.title, clip.libraryName, clip.detail("genres")]
                let entry = CSSearchableItem(
                  uniqueIdentifier: clip.id, domainIdentifier: "MyMedia.Library",
                  attributeSet: fields)
                entry.expirationDate = .distantFuture
                return entry
              }
              if !entries.isEmpty { try await index.indexSearchableItems(entries) }
              if clips.count <= 50 { break }
              offset += 50
            }
          }
          if pendingIndex == nil { UserDefaults.standard.set(version, forKey: key) }
        } catch { continue }
      }
    }
  #endif

  func checkpoint(_ server: String) throws -> MirrorCheckpoint {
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
    let candidates = searchIndex?.candidates(server: server, query: query)
    if candidates?.isEmpty == true { return [] }
    var request = FetchDescriptor<MirroredItem>(
      predicate: #Predicate {
        $0.server == server && (query.isEmpty || $0.terms.localizedStandardContains(query))
      }, sortBy: [SortDescriptor(\.title), SortDescriptor(\.item)])
    if let candidates {
      // Recheck the original predicate for hash collisions and locale-specific matches.
      request.predicate = #Predicate {
        $0.server == server && candidates.contains($0.item)
      }
      return try context.fetch(request).lazy.filter { $0.terms.localizedStandardContains(query) }
        .dropFirst(max(0, offset)).prefix(51).map { try Clip(serializedBytes: $0.payload) }
    }
    request.fetchOffset = max(0, offset)
    request.fetchLimit = 51
    return try context.fetch(request).map { try Clip(serializedBytes: $0.payload) }
  }

  private func invalidateIndex(_ server: String) {
    searchGeneration &+= 1
    if searchIndex?.server == server { searchIndex = nil }
  }

  func isIndexed(_ server: String) -> Bool { searchIndex?.server == server }

  func prepareIndex(_ server: String) async {
    guard !buildingIndex, searchIndex?.server != server,
      let state = try? checkpoint(server), state.count > 0
    else { return }
    buildingIndex = true
    defer { buildingIndex = false }
    let generation = searchGeneration
    var request = FetchDescriptor<MirroredItem>(predicate: #Predicate { $0.server == server })
    // Batch reads require committed rows. apply() saves each delta before invalidating the index.
    request.includePendingChanges = false
    guard let rows = try? context.fetch(request, batchSize: 128), rows.count == state.count else {
      return
    }
    var index = MirrorSearchIndex(server: server, count: rows.count)
    for position in rows.indices {
      if position % 128 == 0 {
        await Task.yield()
        guard !Task.isCancelled, generation == searchGeneration else { return }
      }
      let row = rows[position]
      index.append(row.item, terms: row.terms)
    }
    searchIndex = index
  }

  func clear(_ server: String) throws {
    invalidateIndex(server)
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
      for path in batch.items.flatMap(\.offlineImages) { changes[path, default: 0] += 1 }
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
      if batch.reset || !ids.isEmpty { invalidateIndex(server) }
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
          if let count = image.byteCount ?? image.bytes?.count {
            state.imageBytes -= count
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

}

extension LibraryMirror {
  func image(_ server: String, path: String) throws -> Data? {
    var query = FetchDescriptor<MirrorImage>(
      predicate: #Predicate {
        $0.server == server && $0.path == path
      })
    query.fetchLimit = 1
    return try context.fetch(query).first?.bytes
  }

  private static func fetchImage(_ url: URL) async throws -> Data {
    let bytes = try await ArtworkBytes.shared.load(url, download: downloadImage)
    guard bytes.count <= 8 << 20 else { throw URLError(.dataLengthExceedsMaximum) }
    return bytes
  }

  private static func downloadImage(_ url: URL) async throws -> Data {
    let (file, response) = try await URLSession.shared.download(
      for: URLRequest(url: url, timeoutInterval: 8))
    defer { try? FileManager.default.removeItem(at: file) }
    guard (response as? HTTPURLResponse)?.statusCode == 200,
      let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= 8 << 20
    else { throw URLError(.badServerResponse) }
    return try Data(contentsOf: file)
  }

  // One setting applies independently to every server, even while disconnected.
  func trimImages(limit: Int) throws {
    imageRevision += 1
    let over = FetchDescriptor<MirrorCheckpoint>(predicate: #Predicate { $0.imageBytes > limit })
    for state in try context.fetch(over) {
      try MirrorImage.trim(context, state: state, limit: limit)
    }
  }

  // Cache artwork after committing metadata. Never advance a cursor for a network image request.
  func fillImages(
    _ server: String, limit: Int,
    fetch: @Sendable (URL) async throws -> Data = LibraryMirror.fetchImage
  ) async throws {
    let ticket = generation[server, default: 0]
    let revision = imageRevision
    let now = Date()
    var query = FetchDescriptor<MirrorImage>(
      predicate: #Predicate { $0.server == server && $0.retry <= now },
      sortBy: [SortDescriptor(\.retry)])
    query.fetchLimit = 24
    let state = try checkpoint(server)
    try MirrorImage.trim(context, state: state, limit: limit)
    guard state.imageBytes < limit else { return }
    for image in try context.fetch(query) {
      guard state.imageBytes < limit else { return }
      try Task.checkCancellation()
      let url =
        image.path.hasPrefix("/images/")
        ? URL(string: server)?.appending(path: image.path)
        : Clip.cachedArtwork(image.path, server: server)
      guard let url else { continue }
      let data = try? await fetch(url)
      try Task.checkCancellation()
      guard generation[server, default: 0] == ticket else { throw CancellationError() }
      guard revision == imageRevision else { return }
      if let data, data.count <= limit - state.imageBytes, MirrorImage.decode(data) != nil {
        image.bytes = data
        image.byteCount = data.count
        image.cachedAt = Date()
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

}

extension LibraryMirror {
  func sync(_ server: String, limit: Int, rebuild: Bool = false) async throws {
    let client = try StatusClient.client(server)
    try await sync(server, limit: limit, rebuild: rebuild) { cursor in
      var request = Mymedia_V1_LibraryChangesRequest()
      request.cursor = cursor
      return try await client.libraryChanges(request: request)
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
    try MirrorImage.trim(context, state: state, limit: MirrorImage.budget)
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
        await prepareIndex(server)
        try await fillImages(server, limit: MirrorImage.budget)
        return
      }
      if !delta.more { checkingTail = true }
      cursor = delta.cursor
    }
  }
}
