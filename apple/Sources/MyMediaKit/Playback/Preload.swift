import AVFoundation
import Foundation
import MediaPlayerCore

extension PlayerModel {
  static func startPosition(_ position: Double, back: Int, fromStart: Bool) -> Double {
    fromStart ? 0 : max(0, position - Double(max(0, back)))
  }

  var bufferCapacity: Int { Self.capacity(mode: cache, budget: cap) }

  private static func capacity(mode: String, budget: Int) -> Int {
    (mode == "memory" ? min(1024, budget) : budget) * 1_048_576 * 8 / 10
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

  func makeHLSBuffer(_ result: SessionInfo, preload: Bool = false) async -> HLSBuffer? {
    let budget = min(Int(result.playbackCacheMib), preload ? 32 : 2048)
    guard !finished, !Task.isCancelled,
      ["memory", "disk", "hybrid"].contains(result.playbackCacheMode),
      (16...2048).contains(result.playbackCacheMib), result.url.hasSuffix("/index.m3u8"),
      !native.isExternalPlaybackActive, let origin = try? client.mediaURL(result),
      let (playlist, _) = try? await URLSession.shared.data(from: origin),
      let local = try? HLSBuffer(
        origin: origin, capacity: Self.capacity(mode: result.playbackCacheMode, budget: budget),
        mode: result.playbackCacheMode,
        playlist: playlist)
    else { return nil }
    do {
      try await local.start()
      return local
    } catch {
      local.stop()
      return nil
    }
  }

  func prepareReplacement(_ next: SessionInfo, replacing old: SessionInfo, audio: String)
    async throws -> HLSBuffer?
  {
    if let index = old.externalIndex(audio),
      !next.externalAudio.indices.contains(index)
        || next.externalAudio[index] != old.externalAudio[index]
    {
      await client.close(next.session)
      throw URLError(.resourceUnavailable)
    }
    let replacement = await makeHLSBuffer(next)
    guard !Task.isCancelled, !finished else {
      replacement?.stop()
      await client.close(next.session)
      throw CancellationError()
    }
    return replacement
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
      warm.directBuffer?.promote(capacity: warm.bufferCapacity)
      warm.matroska?.promote(capacity: warm.bufferCapacity)
      warm.hlsBuffer?.promote(capacity: warm.bufferCapacity)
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
