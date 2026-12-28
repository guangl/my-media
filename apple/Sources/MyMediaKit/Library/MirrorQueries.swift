import Foundation
import SwiftData
import SwiftProtobuf

extension LibraryMirror {
  func episodes(_ server: String, relativeTo clip: Clip) throws -> [Clip] {
    guard !clip.workKey.isEmpty, !clip.series.isEmpty else { return [] }
    try Task.checkCancellation()
    let series = clip.series
    var request = FetchDescriptor<MirroredItem>(
      predicate: #Predicate {
        $0.server == server && $0.terms.contains(series)
      }, sortBy: [SortDescriptor(\.item)])
    request.includePendingChanges = false
    var result = [Clip]()
    for row in try context.fetch(request, batchSize: 100) {
      try Task.checkCancellation()
      let entry = try Clip(serializedBytes: row.payload)
      if OfflineScope.series.includes(entry, relativeTo: clip) { result.append(entry) }
    }
    return result
  }

  func page(_ server: String, query: String, offset: Int) throws -> [Clip] {
    try searchPage(server, query: query, library: nil, group: "", offset: offset)
  }

  func searchPage(_ server: String, query: String, library: String?, group: String, offset: Int)
    throws -> [Clip]
  {
    let scoped = library != nil || !group.isEmpty
    let candidates = searchIndex?.candidates(server: server, query: query)
    if candidates?.isEmpty == true { return [] }
    var request = FetchDescriptor<MirroredItem>(
      predicate: #Predicate {
        $0.server == server && (query.isEmpty || $0.terms.localizedStandardContains(query))
      }, sortBy: [SortDescriptor(\.title), SortDescriptor(\.item)])
    if let candidates {
      request.predicate = #Predicate { $0.server == server && candidates.contains($0.item) }
    } else if !scoped {
      request.fetchOffset = max(0, offset)
      request.fetchLimit = 51
      return try context.fetch(request).map { try Clip(serializedBytes: $0.payload) }
    }

    // Apply offsets after collision checks and grouping. Keep unscoped candidates
    // in batches too, and decode only the 50 visible items plus the next-page hint.
    request.includePendingChanges = false
    var seen = Set<String>()
    var hits = [Clip]()
    var skip = max(0, offset)
    for row in try context.fetch(request, batchSize: 100) {
      try Task.checkCancellation()
      if candidates != nil && !row.terms.localizedStandardContains(query) { continue }
      if !scoped && skip > 0 {
        skip -= 1
        continue
      }
      let clip = try Clip(serializedBytes: row.payload)
      if scoped {
        guard Self.include(clip, in: library, group: group, query: query, seen: &seen)
        else { continue }
        if skip > 0 {
          skip -= 1
          continue
        }
      }
      hits.append(clip)
      if hits.count == 51 { break }
    }
    return hits
  }

  private static func include(
    _ clip: Clip, in library: String?, group: String, query: String, seen: inout Set<String>
  ) -> Bool {
    guard library == nil || clip.libraryID == library, matches(clip, group: group, query: query)
    else { return false }
    if group == "episode" || clip.workKey.isEmpty { return true }
    return seen.insert(clip.libraryID + "/" + clip.workKey).inserted
  }

  private static func matches(_ clip: Clip, group: String, query: String) -> Bool {
    switch group {
    case "episode": return !clip.episode.isEmpty
    case "person", "character":
      let keys = group == "person" ? ["actors", "directors", "voices"] : ["characters"]
      return clip.fields.contains(where: {
        keys.contains($0.key) && $0.value.localizedStandardContains(query)
      })

    default: return true
    }
  }
}
