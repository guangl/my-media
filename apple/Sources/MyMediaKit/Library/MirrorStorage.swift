import Foundation
import SwiftData
import SwiftProtobuf

extension LibraryMirror {
  func cachedItems(_ server: String, ids: [String]) throws -> [String: Clip] {
    guard !ids.isEmpty else { return [:] }
    try Task.checkCancellation()
    let request = FetchDescriptor<MirroredItem>(
      predicate: #Predicate { $0.server == server && ids.contains($0.item) })
    var clips: [String: Clip] = [:]
    for row in try context.fetch(request) {
      if let clip = try? Clip(serializedBytes: row.payload), clip.id == row.item {
        clips[row.item] = clip
      }
    }
    return clips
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

  func image(_ server: String, path: String) throws -> Data? {
    var query = FetchDescriptor<MirrorImage>(
      predicate: #Predicate {
        $0.server == server && $0.path == path
      })
    query.fetchLimit = 1
    return try context.fetch(query).first?.bytes
  }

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
