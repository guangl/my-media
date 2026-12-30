import AVFoundation
import Foundation
import UniformTypeIdentifiers

// AVPlayer may stop issuing HTTP requests long before preferredForwardBufferDuration.
// Serve the original bytes, including seek requests, through the same bounded window.
@MainActor public final class DirectBuffer: NSObject, @preconcurrency AVAssetResourceLoaderDelegate
{
  private let origin: URL
  private let duration: Double
  public private(set) var capacity: Int
  private let mode: String
  private let block = 1 << 20
  private var length = 0
  private var type = UTType.mpeg4Movie.identifier
  private var tag: String?
  private var cursor = 0
  private var anchor = 0
  private var tracks = [AVAssetTrack]()
  private var timeline: Task<Void, Never>?
  private var checked: Double?
  private var verifiedUntil = 0.0
  private let history: SeekCache<Int>
  private var blocks = [Int: Data]()
  private var pending = [Int: Task<Data, Error>]()
  private var readers = [ObjectIdentifier: Task<Void, Never>]()
  private var target = 0
  private var stopped = false
  private var retryAfter = ContinuousClock.now
  public private(set) var prefetch: Task<Void, Never>?

  public init(
    origin: URL, duration: Double, capacity: Int, mode: String,
    history: SeekCache<Int> = SeekCache()
  ) {
    self.history = history
    self.origin = origin
    self.duration = duration
    self.mode = mode
    self.capacity = max(capacity, 2 << 20)
    history.configure(mode: mode, forwardCapacity: self.capacity)
  }

  public func promote(capacity: Int) {
    self.capacity = max(self.capacity, capacity)
    history.configure(mode: mode, forwardCapacity: self.capacity)
  }

  // Anonymous file mappings release their storage when the last reader drops the block.
  // Do the disk I/O off the playback thread, including in hybrid mode after the hot window.
  nonisolated static func mapped(_ data: Data) async throws -> Data {
    try await Task.detached(priority: .utility) {
      let url = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: url) }
      try data.write(to: url, options: .withoutOverwriting)
      return try Data(contentsOf: url, options: .alwaysMapped)
    }.value
  }

  public func item() -> AVPlayerItem {
    let asset = AVURLAsset(url: URL(string: "mymedia-buffer://local/\(UUID().uuidString).mp4")!)
    asset.resourceLoader.setDelegate(self, queue: .main)
    timeline = Task { [weak self] in
      guard let video = try? await asset.loadTracks(withMediaType: .video),
        let audio = try? await asset.loadTracks(withMediaType: .audio),
        !video.isEmpty, !Task.isCancelled
      else { return }
      self?.tracks = video + audio
    }
    return AVPlayerItem(asset: asset)
  }

  public func resourceLoader(
    _ resourceLoader: AVAssetResourceLoader,
    shouldWaitForLoadingOfRequestedResource request: AVAssetResourceLoadingRequest
  ) -> Bool {
    guard !stopped else { return false }
    let id = ObjectIdentifier(request)
    readers[id] = Task {
      defer { readers[id] = nil }
      do {
        if length == 0 { _ = try await fetch(0) }
        try Task.checkCancellation()
        if let info = request.contentInformationRequest {
          info.contentType = type
          info.contentLength = Int64(length)
          info.isByteRangeAccessSupported = true
        } else if let data = request.dataRequest {
          var offset = Int(data.currentOffset)
          let end =
            data.requestsAllDataToEndOfResource
            ? length : min(length, Int(data.requestedOffset) + data.requestedLength)
          guard offset >= 0, offset <= end else { throw URLError(.badServerResponse) }
          while offset < end {
            let start = offset / block * block
            let bytes = try await fetch(start)
            try Task.checkCancellation()
            let next = min(end, start + bytes.count)
            guard next > offset else { throw URLError(.badServerResponse) }
            data.respond(with: bytes.subdata(in: (offset - start)..<(next - start)))
            offset = next
            cursor = offset
          }
        }
        if !request.isCancelled { request.finishLoading() }
      } catch {
        if !request.isCancelled { request.finishLoading(with: error) }
      }
    }
    return true
  }

  public func resourceLoader(
    _ resourceLoader: AVAssetResourceLoader, didCancel request: AVAssetResourceLoadingRequest
  ) {
    readers.removeValue(forKey: ObjectIdentifier(request))?.cancel()
  }

  func fetch(_ start: Int) async throws -> Data {
    guard !stopped else { throw URLError(.cancelled) }
    if let data = blocks[start] { return data }
    if let data = history.read(start) {
      insert(data, at: start)
      return data
    }
    if let task = pending[start] { return try await task.value }
    var request = URLRequest(
      url: origin, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 12)
    request.setValue("bytes=\(start)-\(start + block - 1)", forHTTPHeaderField: "Range")
    request.setValue(tag, forHTTPHeaderField: "If-Match")
    let task = Task {
      let (data, response) = try await URLSession.shared.data(for: request)
      try Task.checkCancellation()
      guard let http = response as? HTTPURLResponse, http.statusCode == 206,
        let range = http.value(forHTTPHeaderField: "Content-Range"),
        let total = Int(range.split(separator: "/").last ?? ""), total > start,
        length == 0 || length == total,
        data.count == min(block, total - start),
        range == "bytes \(start)-\(start + data.count - 1)/\(total)",
        let etag = http.value(forHTTPHeaderField: "ETag"), tag == nil || etag == tag
      else { throw URLError(.badServerResponse) }
      length = total
      tag = etag
      if http.mimeType == "video/quicktime" { type = UTType.quickTimeMovie.identifier }
      let useDisk = mode == "disk" || (mode == "hybrid" && blocks.count >= 16)
      let stored = useDisk ? try await Self.mapped(data) : data
      try Task.checkCancellation()
      history.store(stored, for: start)
      insert(stored, at: start)
      return stored
    }
    pending[start] = task
    defer { pending[start] = nil }
    return try await task.value
  }

  private func insert(_ data: Data, at start: Int) {
    if blocks.count >= capacity / block {
      // A backwards seek must evict the far end, never the block just requested.
      let victim = blocks.keys.filter { $0 + block <= anchor }.min() ?? blocks.keys.max()
      if let victim { blocks[victim] = nil }
    }
    blocks[start] = data
  }

  private func contiguousEnd(from offset: Int) -> Int {
    var end = offset
    while end < length {
      let start = end / block * block
      guard let data = blocks[start] else { break }
      end = start + data.count
    }
    return end
  }

  public var ahead: Int { cursor > 0 ? contiguousEnd(from: cursor) - cursor : 0 }

  // Resolve both audio and video sample positions. Never infer playable seconds
  // from average bitrate, especially across variable-bitrate scenes.
  private func extent(at seconds: Double) -> Range<Int>? {
    guard !tracks.isEmpty else { return nil }
    let time = CMTime(seconds: seconds, preferredTimescale: 600)
    var lower = length
    var upper = 0
    for track in tracks {
      guard
        let range = track.makeSampleCursor(presentationTimeStamp: time)?.currentSampleStorageRange,
        range.offset >= 0, range.length > 0, range.offset <= length - Int(range.length)
      else { return nil }
      lower = min(lower, Int(range.offset))
      upper = max(upper, Int(range.offset) + Int(range.length))
    }
    return lower..<upper
  }

  public func update(time: Double, seconds: Double, native: Double, playing: Bool) -> Double {
    guard playing, !stopped, time.isFinite, time >= 0, cursor > 0, duration > 0, length > 0 else {
      suspend()
      return native
    }
    if let checked, time >= checked && time - checked < 1 {
      return max(native, verifiedUntil - time)
    }
    checked = time
    verifiedUntil = time + native
    // Leave room for the next one-second sample and an in-flight block.
    let goal = min(duration, time + seconds + 2)
    guard goal > verifiedUntil else {
      target = 0
      return native
    }
    let limit = capacity / block * block - block
    if let first = extent(at: max(time, verifiedUntil - 1)),
      let last = extent(at: min(duration - 0.001, goal + 1)), first.lowerBound < last.upperBound
    {
      anchor = first.lowerBound
      target = min(last.upperBound, anchor + limit)
      let end = contiguousEnd(from: anchor)
      if end >= last.upperBound {
        verifiedUntil = goal
      } else if end > anchor {
        var high = goal
        while high - verifiedUntil > 1 {
          let mid = (high + verifiedUntil) / 2
          guard let point = extent(at: mid + 1) else { break }
          if point.lowerBound >= anchor && point.upperBound <= end {
            verifiedUntil = mid
          } else {
            high = mid
          }
        }
      }
    } else {
      anchor = cursor
      target = min(
        length, cursor + Int(min(Double(limit), Double(length) / duration * (seconds - native))))
    }
    startPrefetch()
    return max(native, verifiedUntil - time)
  }

  private func startPrefetch() {
    if target > contiguousEnd(from: anchor), prefetch == nil, ContinuousClock.now >= retryAfter {
      prefetch = Task {
        defer { prefetch = nil }
        while !stopped && !Task.isCancelled {
          let next = contiguousEnd(from: anchor)
          guard next < target, next < length else { break }
          do { _ = try await fetch(next / block * block) } catch {
            retryAfter = .now + .seconds(3)
            break
          }
        }
      }
    }
  }

  public func suspend() {
    target = 0
    checked = nil
  }

  public func stop() {
    stopped = true
    suspend()
    timeline?.cancel()
    prefetch?.cancel()
    for reader in readers.values { reader.cancel() }
    for task in pending.values { task.cancel() }
    history.stop()
    blocks.removeAll()
  }
}

extension DirectBuffer {
  // Matroska cues address the same validated byte ranges as the asset loader.
  func read(at offset: Int, count: Int) async throws -> Data {
    guard offset >= 0, count > 0, count <= 16 << 20, offset < Int.max - (17 << 20)
    else { throw URLError(.badServerResponse) }
    var result = Data()
    var position = offset
    while result.count < count && (length == 0 || position < length) {
      try Task.checkCancellation()
      let start = position / block * block
      let bytes = try await fetch(start)
      try Task.checkCancellation()
      let part = bytes.dropFirst(position - start).prefix(count - result.count)
      guard !part.isEmpty else { throw URLError(.badServerResponse) }
      result.append(part)
      position += part.count
      anchor = position
    }
    return result
  }

}
