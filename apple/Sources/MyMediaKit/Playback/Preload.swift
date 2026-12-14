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
    self.warm = nil
    nextID = ""
    warm.pause(false)
    return warm
  }
  func prefetch(_ clip: Clip?) {
    guard !paused, loop.end == nil, let clip, let info else { return }
    guard policy.canPreload(remaining: info.duration - current, buffer: buffer), !waiting else {
      if waiting || buffer < 1 && info.duration - current > 2 { endPreload() }
      return
    }
    guard warmTask == nil else { return }
    let next = PlayerModel(client: client, downloads: downloads)
    next.limit = min(32, cap)
    nextID = clip.id
    warm = next
    warmTask = Task { await next.open(clip, preload: true) }
  }
}
