import AVFoundation

extension PlayerModel {
  var subtitleTime: Double { current - Double(subtitleDelay) / 1000 }

  func adjustDelay(_ key: String, milliseconds: Int) {
    #if os(macOS)
      mpv?.set(key, String(Double(milliseconds) / 1000))
    #endif
  }

  func track(_ kind: String, value: String) {
    if kind == "sid", externalSubtitle(value) {
      subtitle = value
      #if os(macOS)
        mpv?.set("sid", "no")
      #endif
      return
    }
    #if os(macOS)
      if let mpv {
        if kind == "aid" { audio = value } else { subtitle = value }
        mpv.set(kind, value)
        return
      }
    #endif
    if kind == "sid" {
      subtitle = value
      return
    }
    guard !switchingAudio else { return }
    trackError = ""
    if value == "no" || !hasClip {
      audio = value
      native.isMuted = value == "no"
      return
    }
    if offline != nil {
      selectLocalAudio(value)
      return
    }
    switchOnlineAudio(value)
  }
}
