import AVFoundation

extension PlayerModel {
  var actualSpeed: Double { temporary ? 2 : speed }
  var policy: BufferPolicy {
    BufferPolicy(
      limitMiB: limit, speed: actualSpeed, bitrate: info?.bitrate ?? 0, throughput: throughput)
  }

  func draw() {
    #if os(macOS)
      if let frame = mpv?.frame() { image = frame }
    #endif
  }

  func setVolume(_ value: Double) {
    native.volume = Float(value)
    #if os(macOS)
      mpv?.set("volume", String(value * 100))
    #endif
  }
  func step(_ direction: Int) {
    pause(true)
    #if os(macOS)
      if let mpv {
        mpv.step(direction)
        return
      }
    #endif
    if let item = native.currentItem, direction > 0 ? item.canStepForward : item.canStepBackward {
      item.step(byCount: direction)
    } else {
      seek(current + Double(direction) / (info?.fps ?? 24))
    }
  }

}
