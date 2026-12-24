import Foundation
import Observation
import SwiftProtobuf
import VideoToolbox

typealias Clip = Mymedia_V1_CatalogItem
typealias SessionInfo = Mymedia_V1_PlaybackResponse
typealias WatchRequest = Mymedia_V1_WatchStateRequest
typealias WatchReply = Mymedia_V1_WatchStateResponse

struct PlaybackClient: Sendable {
  let address: String

  static func playbackHeaders(
    _ request: Mymedia_V1_PlaybackRequest, hardwareAV1: Bool
  ) -> Headers {
    guard hardwareAV1, request.player == "apple", request.mode == "auto", !request.download else {
      return [:]
    }
    return ["x-mymedia-av1": ["hardware"]]
  }

  func start(
    _ id: String, engine: String, mode: String = "auto", audio: UInt32 = 0, download: Bool = false,
    angle: UInt32 = 0, title: String = ""
  ) async throws
    -> SessionInfo
  {
    let service = try StatusClient.client(address)
    var request = Mymedia_V1_PlaybackRequest()
    request.itemID = id
    request.player = engine
    request.download = download
    request.mode = mode
    request.audio = audio
    request.discAngle = angle
    request.discTitle = title
    #if os(iOS)
      request.device = "iPhone"
    #else
      request.device = "Mac"
    #endif
    let headers = Self.playbackHeaders(
      request, hardwareAV1: VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1))
    return try await service.playback(request: request, headers: headers)
  }

  func watch(_ request: WatchRequest) async throws -> WatchReply {
    try await watch(request, headers: [:])
  }

  fileprivate func watch(_ request: WatchRequest, headers: Headers) async throws -> WatchReply {
    try await StatusClient.client(address).watchState(request: request, headers: headers)
  }

  func records(
    _ action: String, item: String = "", after: String = "", interval: DateInterval? = nil
  ) async throws -> WatchReply {
    var req = WatchRequest()
    req.action = action
    req.itemID = item
    req.after = after
    if let interval {
      req.historyFrom = interval.start.timeIntervalSince1970
      req.historyUntil = interval.end.timeIntervalSince1970
    }
    return try await watch(req)
  }

  enum Fault: String, Sendable {
    case native, buffer, decoder, software, stall, audioOutput, videoOutput, format, loading
  }

  func report(_ fault: Fault, session: String) async {
    var req = WatchRequest()
    req.action = "fault"
    req.session = session
    _ = try? await watch(req, headers: ["x-mymedia-playback-fault": [fault.rawValue]])
  }

  func close(_ session: String) async {
    var req = WatchRequest()
    req.action = "close"
    req.session = session
    _ = try? await watch(req)
  }

  func mediaURL(_ info: SessionInfo) throws -> URL {
    guard let url = URL(string: address), info.url.hasPrefix("/play/"), !info.url.contains("..")
    else { throw URLError(.badURL) }
    return url.appending(path: String(info.url.dropFirst()))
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

// A new sample supersedes the older cumulative snapshot for this session only.
// Keep endpoint queues separate, including across application restarts.
@MainActor @Observable
final class ProgressJournal {
  static let shared = ProgressJournal()
  private let storage: UserDefaults
  @ObservationIgnored private var sending = [String: [CheckedContinuation<Void, Never>]]()
  private(set) var rejected = [String: Set<String>]()
  init(storage: UserDefaults = .standard) { self.storage = storage }
  private func key(_ address: String) -> String { "MyMedia.pending." + address }
  func pending(_ address: String) -> [String: Data] {
    storage.dictionary(forKey: key(address)) as? [String: Data] ?? [:]
  }
  func record(_ req: WatchRequest, for address: String) {
    guard let data = try? req.serializedData() else { return }
    var pending = pending(address)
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
      var current = pending(address)
      if current[session] == bytes {
        current[session] = nil
        storage.set(current, forKey: key(address))
      }
    }
  }
}

struct BufferPolicy {
  var limitMiB: Int
  var speed: Double
  var bitrate: Double
  var throughput: Double
  var forwardMiB: Int { limitMiB * 8 / 10 }
  var forwardSeconds: Double {
    // AVPlayer measures media time. Keep five minutes of viewing within the server budget.
    guard bitrate.isFinite, bitrate > 0 else { return 18 * speed }
    let budget = Double(forwardMiB) * 1_048_576 * 8 / bitrate
    return min(budget, 300 * speed)
  }
  func diagnosis(waiting: Bool, offline: Bool, buffer: Double, reachable: Bool?) -> String? {
    guard waiting else { return nil }
    if offline { return "正在读取本机副本。请检查文件是否完整或尝试其他版本。" }
    if reachable == false { return "播放服务未响应。请检查网络和 NAS 上的源文件。" }
    if buffer >= max(2, 2 * speed) {
      return "已有可播放缓冲，可能正在等待解码或渲染。请检查丢帧或降低倍速。"
    }
    if throughput > 0 && throughput < bitrate * speed {
      return "当前传输速度低于播放需求。请降低倍速或切换较低码率版本。"
    }
    if throughput == 0 { return "尚未收到媒体数据。可测速检查网络，或查看 NAS 读取状态。" }
    return "正在补充播放缓冲。若频繁中断，可调高缓存上限。"
  }

  func canPreload(remaining: Double, buffer: Double) -> Bool {
    remaining > 1 && remaining < 30 && buffer + 0.25 >= min(remaining, 8 * speed)
      && (buffer + 0.25 >= remaining || (bitrate > 0 && throughput > bitrate * speed * 1.5))
  }
}

extension PlaybackClient {
  func probe(_ info: SessionInfo, head: Bool) async throws -> (seconds: Double, bytes: Int) {
    let url = try mediaURL(info).deletingLastPathComponent().appending(path: "speed-test")
    var request = URLRequest(
      url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: head ? 3 : 8)
    request.httpMethod = head ? "HEAD" : "GET"
    let start = ContinuousClock.now
    let (bytes, response) = try await URLSession.shared.data(for: request)
    let seconds = start.duration(to: .now) / .seconds(1)
    guard (response as? HTTPURLResponse)?.statusCode == 200,
      bytes.count == (head ? 0 : 4 << 20)
    else { throw URLError(.badServerResponse) }
    return (seconds, bytes.count)
  }

  func measureNetwork(_ info: SessionInfo) async -> String {
    do {
      let sample = try await probe(info, head: false)
      return String(
        format: "局域网实测 %.1f Mbps", Double(sample.bytes) * 8 / 1e6 / max(0.001, sample.seconds))
    } catch { return "无法完成测速" }
  }

  func measure(_ info: SessionInfo) async -> String {
    do {
      var request = URLRequest(
        url: try mediaURL(info), cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 8)
      request.setValue("bytes=0-4194303", forHTTPHeaderField: "Range")
      let start = Date()
      let (data, response) = try await URLSession.shared.data(for: request)
      guard (response as? HTTPURLResponse)?.statusCode == 206 else { return "服务器未返回分段数据" }
      return String(
        format: "直放实测 %.1f Mbps",
        Double(data.count) * 8 / 1e6 / max(0.001, Date().timeIntervalSince(start)))
    } catch { return "无法完成测速" }
  }
}

#if os(iOS) && DEBUG
  extension PlaybackClient {
    var handsetProbe: Clip? {
      let env = ProcessInfo.processInfo.environment
      guard env["MYMEDIA_PROBE_URL"] == address,
        let item = env["MYMEDIA_PROBE_ITEM"], UUID(uuidString: item) != nil
      else { return nil }
      var clip = Clip()
      clip.id = item
      clip.title = "播放验收"
      return clip
    }
  }
#endif
