import Foundation
import MediaTransferCore
import MyMediaAPI
import MyMediaTransport

enum HomeSource {
  case initial, online, partial, offline

  var showsShelves: Bool { self == .online || self == .partial }

  // An empty ID list does not make a network request. It cannot confirm recovery.
  static func resolved(page: [Clip]?, shelfFailed: Bool, directoryLoaded: Bool) -> Self {
    if shelfFailed && !directoryLoaded && page?.isEmpty != false { return .offline }
    return shelfFailed || page == nil || !directoryLoaded ? .partial : .online
  }
}

struct HomePreview {
  let libraries: [Mymedia_V1_Library]
  let counts: LibraryCounts?
  let clips: [String: Clip]
  let created = ContinuousClock.now

  func valid(at now: ContinuousClock.Instant = .now) -> Bool {
    created.duration(to: now) < .seconds(120)
  }
}

@MainActor
struct HomeRefresh {
  let store: ShelfStore
  let rows: [HomeRow]
  let force: Bool

  struct Result {
    let source: HomeSource
    let directory: LibraryDirectory.Snapshot?
  }

  func load(show: ([Clip], HomeSource) -> Void) async -> Result? {
    let client = store.client
    let revision = ViewingChanges.shared.revision(client.address)
    func current() -> Bool {
      !Task.isCancelled && revision == ViewingChanges.shared.revision(client.address)
    }
    async let listing = try? Self.read { try await store.directory.load(reuseRecent: !force) }
    await ProgressJournal.shared.flush(client)
    await store.loadHome(force: force)
    guard current() else { return nil }
    let failed = store.syncFailed && !store.conflict
    let ids = HomeRow.clipIDs(rows, data: store.data)
    // Don't add a catalog timeout after both independent reads failed.
    let reachable = failed ? await listing != nil : true
    let page = reachable ? try? await Self.read { try await client.clips(ids) } : nil
    guard current() else { return nil }
    if !store.syncFailed, let page { store.rememberHome(page, revision: revision) }
    // Render cards immediately, independently of slower library counts.
    if let page, !page.isEmpty { show(page, failed ? .partial : .online) }
    let directory = await listing
    guard current() else { return nil }
    let source = HomeSource.resolved(
      page: page, shelfFailed: failed, directoryLoaded: directory != nil)
    if let page, page.isEmpty && !failed { show(page, source) }
    return Result(source: source, directory: directory)
  }

  // A Wi-Fi handoff on wake can fail the first request immediately. Only repeat
  // short, transient reads. A full timeout already consumed the retry window.
  static func read<Value>(_ fetch: @MainActor () async throws -> Value) async throws -> Value {
    try Task.checkCancellation()
    let start = ContinuousClock.now
    do {
      return try await fetch()
    } catch {
      let code = (error as? ConnectError)?.code
      guard start.duration(to: .now) < .seconds(2),
        MediaTransfer.transient(error) || code == .unavailable || code == .deadlineExceeded
      else { throw error }
      try await Task.sleep(for: .milliseconds(500))
      try Task.checkCancellation()
      return try await fetch()
    }
  }
}
