import Foundation

// One cache per playback URL. Unlinked mappings never survive a session or
// become visible to another audio track, even when segment names match.
@MainActor public final class SeekCache<Key: Hashable & Sendable> {
  private struct Entry {
    var data: Data
    var write: Task<Void, Never>?
  }

  private var entries = [Key: Entry]()
  private var order = [Key]()
  private(set) var bytes = 0
  public private(set) var capacity = 0
  private var writing = 0
  private var stopped = false

  func configure(mode: String, forwardCapacity: Int) {
    // Respect smaller server policies and the next-episode preload limit.
    if mode == "memory", forwardCapacity >= (1024 << 20) * 8 / 10 {
      capacity = 2 << 30
    }
  }

  public init(capacity: Int = 0) { self.capacity = capacity }

  func read(_ key: Key) -> Data? {
    guard let entry = entries[key] else { return nil }
    order.removeAll { $0 == key }
    order.append(key)
    return entry.data
  }

  // Do not delay a foreground read or accumulate unbounded writes on slow disks.
  func store(_ data: Data, for key: Key) {
    guard !stopped, !data.isEmpty, data.count <= capacity, entries[key] == nil,
      writing + data.count <= 128 << 20
    else { return }
    while bytes + data.count > capacity, let oldest = order.first { remove(oldest) }
    order.append(key)
    bytes += data.count
    writing += data.count
    let write = Task(priority: .utility) { [weak self] in
      let mapped = Task.isCancelled ? nil : try? await DirectBuffer.mapped(data)
      guard let self else { return }
      writing -= data.count
      guard !Task.isCancelled else { return }
      if let mapped {
        entries[key] = Entry(data: mapped)
      } else {
        remove(key)
      }
    }
    entries[key] = Entry(data: data, write: write)
  }

  private func remove(_ key: Key) {
    guard let entry = entries.removeValue(forKey: key) else { return }
    entry.write?.cancel()
    bytes -= entry.data.count
    order.removeAll { $0 == key }
  }

  public func stop() {
    stopped = true
    for entry in entries.values { entry.write?.cancel() }
    entries.removeAll()
    order.removeAll()
    bytes = 0
  }

  func flush() async {
    for entry in entries.values { await entry.write?.value }
  }
}
