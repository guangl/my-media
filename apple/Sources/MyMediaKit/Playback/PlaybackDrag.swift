import Foundation

struct PlaybackDrag {
  static let timelineHeight: CGFloat = 44

  // Long presses include the black bars. Keep edge guards for swipes only.
  static func canHold(translation: CGSize) -> Bool {
    abs(translation.width) + abs(translation.height) < 12
  }

  static func holdSpeed(current: Double, preferred: Double) -> Double {
    if preferred > current && preferred <= 3 { return preferred }
    return current < 2 ? 2 : 3
  }

  static func canDismiss(from start: CGPoint, in size: CGSize) -> Bool {
    start.y > 18 && start.y < size.height - timelineHeight
      && abs(start.x - size.width / 2) < size.width * 0.12
  }

  private(set) var adjustingBrightness: Bool?
  var active: Bool { destination != nil || adjustingBrightness != nil }
  private var original: Double?
  private var startTime: Double?
  private(set) var destination: Double?

  struct Input {
    let translation: CGSize
    let startX: CGFloat
    let size: CGSize
  }

  mutating func update(
    _ input: Input, current: Double, duration: Double,
    volume: inout Double, dimming: inout Double, maximumDimming: Double = 0.85
  ) {
    let delta = input.translation
    let size = input.size
    guard active || abs(delta.width) + abs(delta.height) >= 12 else { return }
    if original == nil && (destination != nil || abs(delta.width) > abs(delta.height)) {
      if startTime == nil { startTime = current }
      let fraction = delta.width / max(1, size.width)
      let extra = min(540, max(0, duration - 1800) / 10)
      let offset = fraction * (min(180, duration) + extra * min(1, abs(fraction)))
      destination = max(0, min(duration, (startTime ?? current) + offset))
    } else if destination == nil {
      let left = adjustingBrightness ?? (input.startX < size.width / 2)
      adjustingBrightness = left
      if original == nil { original = left ? dimming : volume }
      let amount = delta.height / max(1, size.height)
      if left {
        dimming = max(0, min(maximumDimming, (original ?? 0) + amount))
      } else {
        volume = max(0, min(1, (original ?? 1) - amount))
      }
    }
  }
}
