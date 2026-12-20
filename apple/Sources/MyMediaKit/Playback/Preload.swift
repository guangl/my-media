import Foundation

extension PlayerModel {
  static func startPosition(_ position: Double, back: Int, fromStart: Bool) -> Double {
    fromStart ? 0 : max(0, position - Double(max(0, back)))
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
      if let engine = warm.mpv { warm.configureBuffer(engine) }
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
