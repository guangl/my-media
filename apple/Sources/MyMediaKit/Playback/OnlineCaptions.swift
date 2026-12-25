import AVFoundation
import CryptoKit
import Foundation
import MediaPlayerCore
import SwiftUI

extension SessionInfo {
  var hasSubtitles: Bool {
    !sidecars.isEmpty || tracks.contains(where: { $0.hasPrefix("subtitle") })
  }

  // A new file can change the order of the sidecars. Keep saved selections
  // distinct from embedded track numbers and within the progress request limit.
  func sidecarKey(_ index: Int) -> String {
    let name = sidecars[index]
    let occurrence = sidecars.prefix(index).filter { $0 == name }.count
    return "external-\(occurrence)-"
      + Data(SHA256.hash(data: Data(name.utf8))).base64EncodedString()
  }

  func onlineIndex(_ key: String) -> Int? {
    guard key.hasPrefix("external-") else { return nil }
    return sidecars.indices.first { sidecarKey($0) == key }
  }

  func selectedSubtitle() -> String {
    if subtitle.isEmpty || (subtitle.hasPrefix("external-") && onlineIndex(subtitle) == nil) {
      return "auto"
    }
    return subtitle
  }

  func loadSidecar(_ index: Int, client: PlaybackClient) async throws -> SubtitleWindow {
    let url = try sidecarURL(index, client: client)
    let (data, response) = try await URLSession.shared.data(from: url)
    guard (response as? HTTPURLResponse)?.statusCode == 200, data.count <= 8 << 20 else {
      throw URLError(.badServerResponse)
    }
    try Task.checkCancellation()
    let parsed = try SubtitleWindow.sidecar(data, name: sidecars[index])
    guard !parsed.cues.isEmpty else { throw URLError(.cannotDecodeContentData) }
    return parsed
  }

  func sidecarURL(_ index: Int, client: PlaybackClient) throws -> URL {
    guard sidecars.indices.contains(index) else { throw URLError(.badURL) }
    return try client.mediaURL(self).deletingLastPathComponent().appending(path: "sidecar-\(index)")
  }
}

extension PlayerModel {
  func externalSubtitle(_ key: String) -> Bool {
    if let offline { return offline.externalIndex(key) != nil }
    return info?.onlineIndex(key) != nil
  }
}

struct OnlineCaptions: View {
  let info: SessionInfo
  let client: PlaybackClient
  let index: Int
  let time: Double
  var player: PlayerModel?
  var local: OfflinePlayback?
  @State private var window: SubtitleWindow?
  @State private var bitmap: BitmapRenderer?
  @State private var failure = false
  @State private var attempt = 0

  var body: some View {
    VStack {
      if bitmap == nil && window?.cues.first?.style == nil { Spacer() }
      if failure {
        Button("外挂字幕读取失败，重试") { attempt += 1 }
          .buttonStyle(.borderedProminent)
      } else if let bitmap {
        ZStack {
          Color.clear
          if let image = bitmap.frame(at: time) {
            Image(decorative: image, scale: 1).resizable().scaledToFit()
          }
        }.allowsHitTesting(false)
      } else if let window, window.cues.first?.style != nil {
        ScriptCaptions(
          window: window, time: time, video: player?.native.currentItem?.presentationSize ?? .zero)
      } else if let text = window?.text(at: time), !text.isEmpty {
        CaptionLabel(text: text)
      }
    }
    .task(id: attempt) {
      failure = false
      do {
        if info.captionFormat(index)?.isBitmap == true {
          bitmap = BitmapRenderer(try await info.bitmapCaption(index, client: client, local: local))
          return
        }
        let parsed: SubtitleWindow
        if let cached = try local?.sidecarData(index) {
          parsed = try SubtitleWindow.sidecar(cached, name: info.sidecars[index])
          guard !parsed.cues.isEmpty else { throw URLError(.cannotDecodeContentData) }
        } else {
          parsed = try await info.loadSidecar(index, client: client)
        }
        try Task.checkCancellation()
        window = parsed
      } catch {
        if !Task.isCancelled { failure = true }
      }
    }
  }
}
