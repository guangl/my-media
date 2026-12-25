import Foundation
import MyMediaAPI

/// Reuse full metadata without replaying stale progress, favorite or availability state.
@MainActor final class DetailFields {
  static let shared = DetailFields()
  private struct Key: Hashable {
    let server: String
    let id: String
  }
  private struct Entry {
    let revision: String
    let fields: [Mymedia_V1_FieldValue]
    let saved: ContinuousClock.Instant
  }
  private var entries: [Key: Entry] = [:]

  func selection(
    _ row: Clip, server: String, fetch: () async throws -> Clip?
  ) async throws -> Clip {
    if let cached = read(row, server: server) { return cached }
    guard let detail = try await fetch(), DetailPlayback.accepts(detail, replacing: row) else {
      throw URLError(.badServerResponse)
    }
    try Task.checkCancellation()
    save(detail, server: server)
    return detail
  }

  func save(_ item: Clip, server: String, now: ContinuousClock.Instant = .now) {
    guard !item.id.isEmpty, let revision = UInt64(item.revision) else { return }
    let key = Key(server: server, id: item.id)
    if let old = entries[key], let known = UInt64(old.revision), known > revision { return }
    if entries[key] == nil, entries.count >= 48,
      let oldest = entries.min(by: { $0.value.saved < $1.value.saved })
    {
      entries.removeValue(forKey: oldest.key)
    }
    entries[key] = Entry(revision: item.revision, fields: item.fields, saved: now)
  }

  func read(_ item: Clip, server: String, now: ContinuousClock.Instant = .now) -> Clip? {
    guard let hit = entries[Key(server: server, id: item.id)],
      hit.revision == item.revision, hit.saved.duration(to: now) < .seconds(45)
    else { return nil }
    var result = item
    result.fields = hit.fields
    return result
  }
}
