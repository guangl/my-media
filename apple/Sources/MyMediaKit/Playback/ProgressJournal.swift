import Foundation
import MyMediaAPI
import MyMediaTransport
import Observation
import SwiftProtobuf

// Replaying the lead-in or receiving a stale native clock sample must not
// rewind the saved episode. An explicit seek starts a new timeline.
struct ResumeCheckpoint {
  private(set) var position = 0.0
  private(set) var explicitlySought = false

  @MainActor mutating func start(at saved: Double, back: Int, fromStart: Bool) -> Double {
    explicitlySought = false
    position = fromStart ? 0 : saved
    return PlayerModel.startPosition(position, back: back, fromStart: fromStart)
  }

  mutating func seek(to target: Double) {
    explicitlySought = true
    position = target
  }

  mutating func advance(to time: Double) {
    if time.isFinite { position = max(position, time) }
  }
}

// Only the current progress update carries live measurements. Never persist them for replay.
struct PlaybackSample {
  let session: String
  let sequence: UInt32
  let buffer: Double
  let bitrate: Double
  var drops: Int?
  var prefetched: Int?
  var state: String?

  func headers(for request: WatchRequest) -> Headers {
    guard request.session == session, request.sequence == sequence else { return [:] }
    var headers: Headers = [:]
    if let drops, drops >= 0 { headers["x-mymedia-dropped-frames"] = [String(drops)] }
    if let prefetched { headers["x-mymedia-prefetched-bytes"] = [String(prefetched)] }
    if let state { headers["x-mymedia-playback-state"] = [state] }
    if let seconds = UInt32(exactly: buffer.rounded(.down)) {
      headers["x-mymedia-buffer-seconds"] = [String(seconds)]
    }
    if let bps = UInt32(exactly: bitrate.rounded()), bps > 0 {
      headers["x-mymedia-media-bps"] = [String(bps)]
    }
    return headers
  }
}

// A new sample supersedes the older cumulative snapshot for this session only.
// Keep endpoint queues separate, including across application restarts.
@MainActor @Observable
final class ProgressJournal {
  static let shared = ProgressJournal()
  private let storage: UserDefaults
  @ObservationIgnored private var sending = [String: [CheckedContinuation<Void, Never>]]()
  @ObservationIgnored private var closing = [String: [String: String]]()
  private(set) var rejected = [String: Set<String>]()
  init(storage: UserDefaults = .standard) { self.storage = storage }
  private func key(_ address: String) -> String { "MyMedia.pending." + address }
  func pending(_ address: String) -> [String: Data] {
    storage.dictionary(forKey: key(address)) as? [String: Data] ?? [:]
  }
  func record(_ req: WatchRequest, for address: String, closingLibrary: String? = nil) {
    guard let data = try? req.serializedData() else { return }
    var pending = pending(address)
    if let closingLibrary { closing[address, default: [:]][req.session] = closingLibrary }
    pending[req.session] = data
    rejected[address]?.remove(req.session)
    storage.set(pending, forKey: key(address))
  }
  func flush(_ client: PlaybackClient, sample: PlaybackSample? = nil) async {
    await replay(client.address) { request in
      _ = try await client.watch(request, headers: sample?.headers(for: request) ?? [:])
    }
  }

  func discardRejected(_ address: String, session: String, matching bytes: Data) {
    var current = pending(address)
    guard rejected[address]?.contains(session) == true, current[session] == bytes else { return }
    current[session] = nil
    storage.set(current, forKey: key(address))
    rejected[address]?.remove(session)
  }

  func retry(_ client: PlaybackClient) async {
    rejected[client.address] = nil
    await flush(client)
  }

  func replay(_ address: String, send: @MainActor (WatchRequest) async throws -> Void) async {
    // Opening a new session must wait for an in-flight checkpoint. If that
    // send failed, let one waiting caller retry with the latest snapshot.
    if sending[address] != nil {
      await withCheckedContinuation { sending[address, default: []].append($0) }
      if sending[address] != nil {
        await withCheckedContinuation { sending[address, default: []].append($0) }
        return
      }
    }
    guard !Task.isCancelled else { return }
    sending[address] = []
    defer {
      for waiter in sending.removeValue(forKey: address) ?? [] { waiter.resume() }
    }
    while let (session, bytes) = pending(address).first(where: {
      rejected[address]?.contains($0.key) != true
    }) {
      guard let request = try? WatchRequest(serializedBytes: bytes) else {
        rejected[address, default: []].insert(session)
        continue
      }
      do {
        try Task.checkCancellation()
        try await send(request)
      } catch {
        if (error as? ConnectError)?.code != .invalidArgument { return }
        if pending(address)[session] == bytes {
          rejected[address, default: []].insert(session)
        }
        continue
      }
      acknowledge(address, session: session, matching: bytes)
    }
  }

  private func acknowledge(_ address: String, session: String, matching bytes: Data) {
    var current = pending(address)
    guard current[session] == bytes else { return }
    current[session] = nil
    storage.set(current, forKey: key(address))
    if let library = closing[address]?.removeValue(forKey: session) {
      ViewingChanges.shared.playbackSaved(address, library: library)
    }
  }
}
