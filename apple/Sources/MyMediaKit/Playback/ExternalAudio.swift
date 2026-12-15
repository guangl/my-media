import CryptoKit
import Foundation

extension SessionInfo {
  var embeddedAudioCount: Int { tracks.filter { $0.hasPrefix("audio") }.count }

  func externalIndex(_ value: String) -> Int? {
    guard let number = Int(value), number > embeddedAudioCount else { return nil }
    let index = number - embeddedAudioCount - 1
    return externalAudio.indices.contains(index) ? index : nil
  }

  func savedAudio(_ value: String) -> String {
    guard let index = externalIndex(value) else { return value }
    return "companion-"
      + Data(SHA256.hash(data: Data(externalAudio[index].utf8))).base64EncodedString()
  }

  func restoredAudio(offline: Bool) -> String {
    guard audio.hasPrefix("companion-") else { return audio }
    if !offline {
      for index in externalAudio.indices {
        let value = String(embeddedAudioCount + index + 1)
        if savedAudio(value) == audio { return value }
      }
    }
    return "auto"
  }

  func companionURLs(for video: URL) -> [URL] {
    externalAudio.indices.map { video.deletingLastPathComponent().appending(path: "audio-\($0)") }
  }
}
