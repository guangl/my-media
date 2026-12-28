import Foundation
import MyMediaAPI

// Use elapsed time (including sleep) while the app is alive. After a restart,
// reuse the last measured wall-clock offset until the server is reachable.
@MainActor
final class ViewingClock {
  static let shared = ViewingClock()
  private let storage: UserDefaults
  private var samples = [String: (ContinuousClock.Instant, Double)]()

  init(storage: UserDefaults = .standard) { self.storage = storage }

  private func key(_ address: String) -> String { "MyMedia.clockOffset." + address }

  func refresh(_ client: PlaybackClient) async {
    let start = ContinuousClock.now
    if let (previous, _) = samples[client.address], previous.duration(to: start) < .seconds(300) {
      return
    }
    guard let reply = try? await client.records("clock") else { return }
    calibrate(client.address, server: reply.latestUnix, start: start)
  }

  func calibrate(
    _ address: String, server: Double, start: ContinuousClock.Instant,
    end: ContinuousClock.Instant = .now, wall: Double = Date().timeIntervalSince1970
  ) {
    let delay = start.duration(to: end)
    guard delay >= .zero, delay < .seconds(2), server > 0, server.isFinite else { return }
    let estimate = server + (delay / .seconds(1)) / 2
    samples[address] = (end, estimate)
    storage.set(estimate - wall, forKey: key(address))
  }

  func now(
    _ address: String, instant: ContinuousClock.Instant = .now,
    wall: Double = Date().timeIntervalSince1970
  ) -> Double {
    if let (sample, server) = samples[address] {
      return server + sample.duration(to: instant) / .seconds(1)
    }
    return wall + storage.double(forKey: key(address))
  }
}

// WatchState returns the latest update and count for the whole history, even
// when the page cursor is at the end. Advance past old rows so idle checks
// return only the aggregate, including changes to an existing session.
struct ViewingSnapshot {
  private(set) var cursor = ""
  private var latest: Double?
  private var count: UInt32 = 0

  mutating func receive(_ reply: WatchReply) -> Bool {
    let changed = latest != nil && (latest != reply.latestUnix || count != reply.count)
    if let last = reply.records.last { cursor = last.session }
    if reply.count == 0 { cursor = "" }
    latest = reply.latestUnix
    count = reply.count
    return changed
  }
}
