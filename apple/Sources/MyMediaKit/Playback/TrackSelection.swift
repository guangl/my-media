import AVFoundation

extension PlayerModel {
  var hasClip: Bool { !clipID.isEmpty }

  func switchAngle(_ angle: UInt32) {
    guard let info, offline == nil, !switchingAudio, angle != discAngle, angle <= info.discAngles
    else { return }
    endPreload()
    trackError = ""
    switchOnlineAudio(audio, angle: angle)
  }

  var subtitleTime: Double { (current - Double(subtitleDelay) / 1000) * captionRate }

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

      subtitle = value
      return
    }
    guard !switchingAudio else { return }
    trackError = ""
    if value == "no" || !hasClip {
      audio = value
      native.isMuted = value == "no"
      updateMatroska()
      return
    }
    if offline != nil {
      selectLocalAudio(value)
      return
    }
    switchOnlineAudio(value)
  }
}

extension PlayerModel {
  func switchTitle(_ title: String) {
    guard let info, offline == nil, !switchingAudio, title != info.discTitle,
      title.isEmpty || info.discTitles.contains(title)
    else { return }
    endPreload()
    trackError = ""
    switchOnlineAudio("auto", angle: 0, title: title)
  }
  func resetTitle() {
    skipTask?.cancel()
    undoExpiry?.cancel()
    undoPosition = nil
    skips = SkipState()

    ended = false
    importedCaptions = nil
  }
}
