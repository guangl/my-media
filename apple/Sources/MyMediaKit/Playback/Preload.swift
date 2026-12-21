import AVFoundation
import Foundation

extension PlayerModel {
  static func startPosition(_ position: Double, back: Int, fromStart: Bool) -> Double {
    fromStart ? 0 : max(0, position - Double(max(0, back)))
  }

  var directCapacity: Int {
    (cache == "memory" ? min(512, cap) : cap) * 1_048_576 * 8 / 10
  }

  func applyCachePolicy(_ session: SessionInfo, preload: Bool) {
    let budget = Int(session.playbackCacheMib)
    let valid =
      (16...2048).contains(budget)
      && ["memory", "disk", "hybrid"].contains(session.playbackCacheMode)
    cache = valid ? session.playbackCacheMode : "memory"
    limit = valid ? budget : 128
    if preload { limit = min(32, limit) }
  }

  func prepareHLSBuffer(_ result: SessionInfo) async {
    guard !finished, !Task.isCancelled, result.playbackCacheMode == "memory",
      (16...2048).contains(result.playbackCacheMib), result.url.hasSuffix("/index.m3u8"),
      !native.isExternalPlaybackActive, let origin = try? client.mediaURL(result),
      let (playlist, _) = try? await URLSession.shared.data(from: origin),
      let local = try? HLSBuffer(
        origin: origin, capacity: min(512, Int(result.playbackCacheMib)) * 1_048_576 * 8 / 10,
        playlist: playlist)
    else { return }
    do {
      try await local.start()
      hlsBuffer = local
    } catch { local.stop() }
  }

  func stopHLSBuffer() {
    hlsBuffer?.stop()
    hlsBuffer = nil
  }

  func endPreload() {
    warmTask?.cancel()
    warmTask = nil
    warm?.close()
    warm = nil
    nextID = ""
  }
  func take(_ id: String) -> PlayerModel? {
    guard id == nextID, let warm, warm.error.isEmpty, warm.info != nil else { return nil }
    warmTask = nil
    self.warm = nil
    nextID = ""
    if let info = warm.info, warm.offline == nil {
      warm.applyCachePolicy(info, preload: false)
      warm.directBuffer?.promote(capacity: warm.directCapacity)
    }
    warm.pause(false)
    return warm
  }
  func prefetch(_ clip: Clip?) {
    guard let clip, let info, !waiting else {
      endPreload()
      return
    }
    if nextID != clip.id, warm != nil { endPreload() }
    let remaining = info.duration - current
    guard policy.canPreload(remaining: remaining, buffer: buffer) else {
      // A pending next episode must also yield when bandwidth falls. Keep
      // it for the final handoff if the rest of the current episode is cached.
      if buffer + 0.25 < remaining { endPreload() }
      return
    }
    guard !paused else { return }
    guard warmTask == nil else { return }
    let next = PlayerModel(client: client, downloads: downloads)
    next.limit = min(32, cap)
    next.cache = cache
    nextID = clip.id
    warm = next
    warmTask = Task {
      guard !Task.isCancelled else { return }
      await next.open(clip, preload: true)
    }
  }
}
