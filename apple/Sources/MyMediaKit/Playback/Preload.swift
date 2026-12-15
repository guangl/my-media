import Foundation

extension PlayerModel {
  static func startPosition(_ position: Double, back: Int, fromStart: Bool) -> Double {
    fromStart ? 0 : max(0, position - Double(max(0, back)))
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
    warm.pause(false)
    return warm
  }
  func prefetch(_ clip: Clip?) {
    guard loop.end == nil, let clip, let info, !waiting else {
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
