import AVFoundation

extension PlayerModel {
  func switchAngle(_ angle: UInt32) {
    guard let info, offline == nil, !switchingAudio, angle != discAngle, angle <= info.discAngles
    else { return }
    endPreload()
    trackError = ""
    switchOnlineAudio(audio, angle: angle)
  }

  var subtitleTime: Double { (current - Double(subtitleDelay) / 1000) * captionRate }

  func adjustDelay(_ key: String, milliseconds: Int) {
    #if os(macOS)
      mpv?.set(key, String(Double(milliseconds) / 1000))
    #endif
  }

  func selectTrack(_ kind: String, value: String) {
    if let info {
      trackPreferences?.remember(kind, value: value, info: info, offline: offline != nil)
    }
    endPreload()
    track(kind, value: value)
  }

  func track(_ kind: String, value: String) {
    if kind == "sid", subtitle == value, externalSubtitle(value) { return }
    if kind == "sid" {
      importedCaptions = nil
      #if os(macOS)
        mpv?.removeCaption()
      #endif
    }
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
