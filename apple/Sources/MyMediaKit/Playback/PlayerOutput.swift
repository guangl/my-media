import AVFoundation

extension PlayerModel {
  var actualSpeed: Double { temporary ? 2 : speed }
  var policy: BufferPolicy {
    BufferPolicy(
      limitMiB: cap, speed: actualSpeed, bitrate: info?.bitrate ?? 0, throughput: throughput)
  }

  var effectiveRate: Float { paused || primingSeek ? 0 : Float(actualSpeed) }

  func setRate(_ value: Double, boost: Bool = false) {
    temporary = boost
    if !boost { speed = min(2, max(0.5, value)) }
    #if os(macOS)
      if let mpv {
        mpv.set("speed", String(actualSpeed))
        return
      }
    #endif
    native.rate = effectiveRate
  }

  func updatePauseOutput() {
    #if os(macOS)
      if let mpv {
        mpv.set("pause", paused ? "yes" : "no")
        mpv.set("speed", String(actualSpeed))
        return
      }
    #endif
    native.rate = effectiveRate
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
    func drawWithoutDisplayLink() {
      // Display callbacks may stop when the source window is hidden or minimised.
      if let tick = mpv?.lastDisplayTick, !paused, tick.duration(to: .now) < .milliseconds(120) {
        return
      }
      draw()
    }

    func configureMPV(_ mpv: MPV) {
      OutputPreferences().apply(to: mpv)
      mpv.set("demuxer-cache-dir", URL.cachesDirectory.path)
      mpv.set("demuxer-cache-unlink-files", "immediate")
      mpv.set("cache-on-disk", cache == "memory" ? "no" : "yes")
      mpv.set("demuxer-max-bytes", "\(policy.forwardMiB)MiB")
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
