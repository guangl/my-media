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
}
