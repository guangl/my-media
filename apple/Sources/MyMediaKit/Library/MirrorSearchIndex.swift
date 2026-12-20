import Foundation
import SwiftData
import SwiftProtobuf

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

// One bit per item in each hashed character bucket. Cap at 16 MiB per
// active mirror and fall back to the original query for broad matches.
struct MirrorSearchIndex {
  let server: String
  private let locale = Locale.current
  private var ids = [String]()
  private var bits = [UInt64]()
  private let width: Int

  init(server: String, count: Int = 0) {
    self.server = server
    let blocks = max(1, (count + 63) / 64)
    var size = 8192
    while size > 1 && size > (16 << 20) / 8 / blocks { size /= 2 }
    width = size
    bits.reserveCapacity(blocks * size)
    ids.reserveCapacity(count)
  }

  private static func grams(_ text: String, locale: Locale, visit: (Int) -> Void) {
    let normalized = text.folding(
      options: [.caseInsensitive, .widthInsensitive, .diacriticInsensitive], locale: locale)
    var previousPair: UInt32?
    var last: UInt32?
    for scalar in normalized.unicodeScalars {
      if let last {
        let pair = (last &* 16_777_619) ^ scalar.value
        visit(Int(pair))
        if let previousPair { visit(Int((previousPair &* 16_777_619) ^ scalar.value)) }
        previousPair = pair
      }
      last = scalar.value
    }
  }

  mutating func append(_ id: String, terms: String) {
    let bit = ids.count % 64
    if bit == 0 { bits.append(contentsOf: repeatElement(0, count: width)) }
    let base = bits.count - width
    let mask = UInt64(1) << bit
    let bucketMask = width - 1
    Self.grams(terms, locale: locale) { bits[base + ($0 & bucketMask)] |= mask }
    ids.append(id)
  }

  func candidates(server: String, query: String) -> [String]? {
    guard self.server == server, !query.isEmpty, locale == .current else { return nil }
    var buckets = Set<Int>()
    Self.grams(query, locale: locale) { buckets.insert($0 & (width - 1)) }
    guard !buckets.isEmpty else { return nil }
    var matches = [String]()
    for base in stride(from: 0, to: bits.count, by: width) {
      var mask = UInt64.max
      for bucket in buckets {
        mask &= bits[base + bucket]
        if mask == 0 { break }
      }
      while mask != 0 {
        matches.append(ids[base / width * 64 + mask.trailingZeroBitCount])
        if matches.count > 400 { return nil }
        mask &= mask - 1
      }
    }
    return matches
  }
}

extension LibraryMirror {
  func searchPage(_ server: String, query: String, library: String?, group: String, offset: Int)
    throws -> [Clip]
  {
    if library == nil && group.isEmpty { return try page(server, query: query, offset: offset) }
    var seen = Set<String>()
    var hits = [Clip]()
    var skip = offset
    let candidates = searchIndex?.candidates(server: server, query: query)
    if candidates?.isEmpty == true { return [] }
    var request = FetchDescriptor<MirroredItem>(
      predicate: #Predicate {
        $0.server == server && (query.isEmpty || $0.terms.localizedStandardContains(query))
      }, sortBy: [SortDescriptor(\.title), SortDescriptor(\.item)])
    if let candidates {
      request.predicate = #Predicate { $0.server == server && candidates.contains($0.item) }
    }
    request.includePendingChanges = false
    for row in try context.fetch(request, batchSize: 100) {
      try Task.checkCancellation()
      if candidates != nil && !row.terms.localizedStandardContains(query) { continue }
      let clip = try Clip(serializedBytes: row.payload)
      guard library == nil || clip.libraryID == library else { continue }
      guard Self.matches(clip, group: group, query: query) else { continue }
      if group != "episode", !clip.workKey.isEmpty,
        !seen.insert(clip.libraryID + "/" + clip.workKey).inserted
      {
        continue
      }
      if skip > 0 {
        skip -= 1
        continue
      }
      hits.append(clip)
      if hits.count == 51 { return hits }
    }
    return hits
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
