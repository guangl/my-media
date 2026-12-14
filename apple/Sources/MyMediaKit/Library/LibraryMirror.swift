import Foundation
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

@Model final class MirrorCheckpoint {
  @Attribute(.unique) var server: String
  var cursor = ""
  var count = 0
  var size = 0
  init(_ server: String) { self.server = server }
}

struct MirrorStatus: Equatable, Sendable {
  let cursor: String
  let count: Int
  let size: Int
}

actor LibraryMirror {
  static let shared = try? LibraryMirror(
    directory: URL.applicationSupportDirectory.appending(path: "LibraryMirror"))
  private let context: ModelContext
  private var active = Set<String>()
  private var generation = [String: Int]()

  init(directory: URL) throws {
    var folder = directory
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    var flags = URLResourceValues()
    flags.isExcludedFromBackup = true
    try folder.setResourceValues(flags)
    let config = ModelConfiguration(
      url: folder.appending(path: "catalog.store"), cloudKitDatabase: .none)
    let container = try ModelContainer(
      for: MirroredItem.self, MirrorCheckpoint.self, configurations: config)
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
    return MirrorStatus(cursor: state.cursor, count: state.count, size: state.size)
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
      if batch.reset {
        try context.delete(model: MirroredItem.self, where: #Predicate { $0.server == server })
        state.count = 0
      } else {
        for row in old { context.delete(row) }
        state.count -= old.count
      }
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

  func sync(_ server: String, limit: Int) async throws {
    while active.contains(server) {
      try await Task.sleep(for: .milliseconds(100))
    }
    active.insert(server)
    defer { active.remove(server) }
    let ticket = generation[server, default: 0]
    let client = try StatusClient.client(server)
    var request = Mymedia_V1_LibraryChangesRequest()
    request.cursor = try checkpoint(server).cursor
    while true {
      try Task.checkCancellation()
      let delta = try await client.libraryChanges(request: request).result.get()
      try Task.checkCancellation()
      guard generation[server, default: 0] == ticket else { throw CancellationError() }
      guard !delta.more || delta.cursor != request.cursor else {
        throw URLError(.badServerResponse)
      }
      if delta.cursor != request.cursor || delta.reset {
        try apply(delta, server: server, limit: limit)
      }
      if !delta.more { return }
      request.cursor = delta.cursor
    }
  }
}
