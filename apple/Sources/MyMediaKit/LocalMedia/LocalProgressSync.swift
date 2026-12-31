import Foundation
import Observation

private struct PendingPosition: Codable {
  let current: LocalMediaProgress
  let uncertain: LocalMediaProgress?
}

/// One writer per item revision. Keep failed writes across launches, scoped to the active server.
@MainActor
final class LocalProgressJournal {
  static let shared = LocalProgressJournal()
  private let storage: UserDefaults
  private let key = "MyMedia.localMedia.pending"
  private var pending: [LocalMediaKey: PendingPosition]
  private var writers: [LocalMediaKey: LocalProgressSync] = [:]

  init(storage: UserDefaults = .standard) {
    self.storage = storage
    pending =
      (try? JSONDecoder().decode(
        [LocalMediaKey: PendingPosition].self, from: storage.data(forKey: key) ?? Data())) ?? [:]
  }

  func session(_ client: LocalMediaClient) -> LocalProgressSync {
    writers[client.key]
      ?? LocalProgressSync(
        client: client, journal: self, pending: pending[client.key]?.current,
        uncertain: pending[client.key]?.uncertain)
  }

  fileprivate func save(_ writer: LocalProgressSync, pending value: LocalMediaProgress?) {
    let id = writer.client.key
    writers[id] = value == nil ? nil : writer
    pending[id] = value.map { PendingPosition(current: $0, uncertain: writer.uncertain) }
    storage.set(try? JSONEncoder().encode(pending), forKey: key)
  }

  func flush(_ address: String) async {
    for id in pending.keys where id.address == address {
      guard !Task.isCancelled else { return }
      guard let client = try? LocalMediaClient(key: id) else { continue }
      await session(client).flush()
    }
  }
}

@MainActor @Observable
final class LocalProgressSync {
  let client: LocalMediaClient
  private let journal: LocalProgressJournal
  private(set) var current = LocalMediaProgress()
  private(set) var warning: String?
  private(set) var blocked = false
  private(set) var dirty: Bool
  @ObservationIgnored fileprivate var uncertain: LocalMediaProgress?
  @ObservationIgnored private var sending: Task<Void, Never>?

  fileprivate init(
    client: LocalMediaClient, journal: LocalProgressJournal, pending: LocalMediaProgress?,
    uncertain: LocalMediaProgress?
  ) {
    self.client = client
    self.journal = journal
    self.uncertain = uncertain
    dirty = pending != nil
    if let pending { current = pending }
  }

  /// Called on entry, never to move an active reader or audio player underneath the user.
  func refresh(fallback: LocalMediaProgress? = nil) async throws {
    await flush()
    guard !dirty else { return }
    let fresh: LocalMediaProgress
    do {
      fresh = try await client.progress()
    } catch is URLError {
      try Task.checkCancellation()
      if !dirty, let fallback, fallback.version > current.version { current = fallback }
      warning = "暂时无法获取最新进度。"
      return
    } catch LocalMediaError.unavailable {
      stop("服务端无法同步此文件，请检查版本或重新扫描。")
      return
    }
    guard !dirty, fresh.version >= current.version else { return }
    current = fresh
    blocked = false
    warning = nil
  }

  func report(_ position: LocalMediaPosition) {
    guard !blocked, position != current.position || current.version == 0 && !dirty else { return }
    current = LocalMediaProgress(version: current.version, position: position)
    dirty = true
    journal.save(self, pending: current)
    startSending()
  }

  private func startSending() {
    guard sending == nil, dirty else { return }
    sending = Task {
      defer { sending = nil }
      while dirty {
        // Replay an unacknowledged request before sending a later scroll or seek.
        let request = uncertain ?? current
        do {
          let saved = try await client.progress(request)
          guard saved.version > request.version else { throw URLError(.cannotParseResponse) }
          acknowledge(saved, request: request)
        } catch LocalMediaError.conflict(let remote) {
          // A previous PUT can commit even if the client never received the reply.
          if let uncertain, remote.position == uncertain.position,
            remote.version > 0, remote.version - 1 == uncertain.version
          {
            acknowledge(remote, request: uncertain)
          } else {
            current = remote
            stop("其他设备已更新进度。请重新打开以继续同步。")
          }
        } catch LocalMediaError.unavailable {
          stop("文件已变化或不可用，请刷新媒体库。")
        } catch LocalMediaError.rejected {
          stop("进度未被接受，请重新打开。")
        } catch {
          if uncertain == nil { uncertain = request }
          journal.save(self, pending: current)
          warning = "进度已存本机，连接恢复后同步。"
          break
        }
      }
    }
  }

  private func acknowledge(_ saved: LocalMediaProgress, request: LocalMediaProgress) {
    uncertain = nil
    dirty = current.position != request.position
    current = dirty ? LocalMediaProgress(version: saved.version, position: current.position) : saved
    warning = nil
    journal.save(self, pending: dirty ? current : nil)
  }

  private func stop(_ message: String) {
    uncertain = nil
    warning = message
    blocked = true
    dirty = false
    journal.save(self, pending: nil)
  }

  func flush() async {
    if dirty { journal.save(self, pending: current) }
    startSending()
    await sending?.value
  }
}
