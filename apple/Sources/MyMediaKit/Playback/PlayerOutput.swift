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

#if os(macOS)
  extension PlayerModel {
    func configureMPV(_ mpv: MPV) {
      OutputPreferences().apply(to: mpv)
      mpv.set("demuxer-cache-dir", URL.cachesDirectory.path)
      mpv.set("demuxer-cache-unlink-files", "immediate")
      mpv.set("cache-on-disk", cache == "memory" ? "no" : "yes")
      mpv.set("demuxer-max-bytes", "\(cap*8/10)MiB")
      mpv.set("demuxer-max-back-bytes", "\(cache=="disk" ? 1 : cap/5)MiB")
      mpv.set("cache-secs", String(policy.forwardSeconds))
      mpv.set("speed", String(actualSpeed))
      mpv.set("aid", audio)
      mpv.set("sid", externalSubtitle(subtitle) ? "no" : subtitle)
      mpv.set("audio-pitch-correction", "yes")
      mpv.set("pause", paused ? "yes" : "no")
    }
  }
#endif
