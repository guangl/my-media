import Foundation
import MyMediaAPI

/// Shared by the sidebar, home and library browser for one server.
/// Automatic sidebar and home loads may share a just-finished snapshot. Manual refresh stays fresh.
@MainActor
final class LibraryDirectory {
  struct Snapshot: Sendable {
    let libraries: [Mymedia_V1_Library]
    let counts: LibraryCounts?
    var visible: [Mymedia_V1_Library] { counts?.visible(libraries) ?? libraries }
  }

  private let fetch: @MainActor () async throws -> Snapshot
  private var pending: Task<Snapshot, Error>?
  private var recent: (time: ContinuousClock.Instant, value: Snapshot)?

  private let now: () -> ContinuousClock.Instant

  init(
    now: @escaping () -> ContinuousClock.Instant = { .now },
    fetch: @escaping @MainActor () async throws -> Snapshot
  ) {
    self.now = now
    self.fetch = fetch
  }

  convenience init(address: String) {
    self.init {
      async let counts = try? LibraryCounts.load(address)
      let listing = try await SystemRPC(address).listLibraries(request: .init())
      return await Snapshot(libraries: listing.libraries, counts: counts)
    }
  }

  func load(reuseRecent: Bool = false) async throws -> Snapshot {
    try Task.checkCancellation()
    if let pending { return try await pending.value }
    if reuseRecent, let recent, recent.time.duration(to: now()) < .seconds(1) {
      return recent.value
    }
    recent = nil
    let task = Task {
      defer { pending = nil }
      let value = try await fetch()
      recent = (now(), value)
      return value
    }
    pending = task
    return try await task.value
  }
}
