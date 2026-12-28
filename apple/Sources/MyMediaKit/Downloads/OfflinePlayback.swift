import AVFoundation
import Foundation
import MediaPlayerCore
import SwiftUI

extension CaptionFormat {
  // Match the formats exported by the server's Apple download encoder.
  fileprivate var downloadExtension: String? {
    switch self {
    case .styled: "ass"
    case .pgs: "sup"
    case .plain, .subRip, .webVTT: "srt"
    case .vobSub, .matroska: nil
    }
  }
}

extension SessionInfo {
  // Apple downloads append exported embedded subtitles after the original sidecars.
  // The server can select an original track by number when only its title says 简体.
  func downloadedSubtitleIndex() -> Int? {
    guard subtitleMode != "off" else { return nil }
    if let index = onlineIndex(subtitle) { return index }
    guard let number = Int(subtitle), number > 0 else { return nil }
    let rows = tracks.filter { $0.hasPrefix("subtitle") }
    guard number <= rows.count else { return nil }
    let exports = rows.enumerated().compactMap { index, row in
      SubtitleWindow.format(of: row)?.downloadExtension.map { (number: index + 1, ext: $0) }
    }
    let start = sidecars.count - exports.count
    guard start >= 0 else { return nil }
    // A missing export must not shift the selection onto an unrelated file.
    for (offset, track) in exports.enumerated() {
      let slot = start + offset
      let name = sidecars[slot]
      guard name.hasPrefix("track-\(slot)."), name.hasSuffix(".\(track.ext)") else { return nil }
    }
    return exports.firstIndex { $0.number == number }.map { start + $0 }
  }
}

@MainActor
final class OfflinePlayback {
  let store: DownloadStore
  let copy: OfflineCopy
  let file: URL
  let session: SessionInfo
  let companionAudio: [URL]
  private var began = 0.0
  private var finished = false

  init?(store: DownloadStore?, client: PlaybackClient, clip: Clip, native: Bool) {
    guard let store, let row = try? store.lookup(client.address, item: clip.id),
      let url = store.localFile(row), var info = row.info, !info.session.isEmpty,
      info.duration > 0
    else { return nil }
    self.store = store
    copy = row
    file = url
    info.session = UUID().uuidString.lowercased()
    info.reason = "设备上的离线副本"
    info.position = row.watched ? 0 : row.position
    let audio = info.externalAudio.indices.map { store.localAudio(row, index: $0) }
    companionAudio = !native && audio.allSatisfy { Self.regular($0, limit: 16 << 30) } ? audio : []
    if companionAudio.isEmpty { info.externalAudio = [] }
    let selection = native ? info.downloadedSubtitleIndex() : info.onlineIndex(info.subtitle)
    if native { info.tracks.removeAll { $0.hasPrefix("subtitle") } }
    info.tracks += info.sidecars.map { name in
      let ext = URL(fileURLWithPath: name).pathExtension.lowercased()
      return "subtitle · " + (CaptionFormat(filename: name)?.isText == false ? ext : "text") + " "
        + name
    }
    let embedded = info.tracks.filter { $0.hasPrefix("subtitle") }.count - info.sidecars.count
    if info.subtitleMode == "off" {
      info.subtitle = "no"
    } else if let index = selection {
      info.subtitle = String(embedded + index + 1)
    } else if info.subtitleMode.isEmpty {
      info.subtitle = info.sidecars.isEmpty ? "auto" : String(embedded + 1)
    } else if native {
      info.subtitle = "no"
    }
    session = info
    store.playing[row.key, default: 0] += 1
  }

  func checkpoint(_ request: inout WatchRequest) {
    if began == 0 { began = ViewingClock.shared.now(copy.server) }
    request.offlineSource = copy.info?.session ?? ""
    request.itemID = copy.item
    request.offlineStarted = began
    copy.position = request.position
    copy.watched = request.watched
    store.persist()
  }

  func finish() {
    guard !finished else { return }
    finished = true
    if let count = store.playing[copy.key], count > 1 {
      store.playing[copy.key] = count - 1
      return
    }
    store.playing[copy.key] = nil
    if copy.watched && UserDefaults.standard.bool(forKey: "removeWatchedDownloads") {
      do { try store.remove(copy) } catch { store.message = "无法清理已看副本" }
    }
  }

  func externalIndex(_ value: String) -> Int? {
    let embedded = session.tracks.filter { $0.hasPrefix("subtitle") }.count - session.sidecars.count
    guard let number = Int(value), session.sidecars.indices.contains(number - embedded - 1) else {
      return nil
    }
    return number - embedded - 1
  }

  static func regular(_ url: URL, limit: Int) -> Bool {
    guard
      let attributes = try? url.resourceValues(forKeys: [
        .fileSizeKey, .isSymbolicLinkKey, .isRegularFileKey,
      ]), attributes.isRegularFile == true, attributes.isSymbolicLink != true,
      let size = attributes.fileSize
    else { return false }
    return size > 0 && size <= limit
  }

  func graphicFile(_ index: Int, paired: Bool = false) throws -> URL {
    guard session.sidecars.indices.contains(index) else { throw URLError(.badURL) }
    var file = store.sidecar(copy, index: index)
    if paired { file = file.appendingPathExtension("sub") }
    guard Self.regular(file, limit: 128 << 20) else { throw URLError(.cannotDecodeContentData) }
    return file
  }

  func sidecarData(_ index: Int) throws -> Data {
    guard session.sidecars.indices.contains(index) else { throw URLError(.badURL) }
    let file = store.sidecar(copy, index: index)
    let attributes = try file.resourceValues(forKeys: [
      .fileSizeKey, .isSymbolicLinkKey, .isRegularFileKey,
    ])
    guard attributes.isRegularFile == true, attributes.isSymbolicLink != true,
      let size = attributes.fileSize, (1...(8 << 20)).contains(size)
    else { throw URLError(.cannotDecodeContentData) }
    return try Data(contentsOf: file)
  }

  func subtitleWindow(_ index: Int) throws -> SubtitleWindow {
    let data = try sidecarData(index)
    return try SubtitleWindow.sidecar(data, name: session.sidecars[index])
  }

}

extension PlayerModel {
  func selectLocalAudio(_ value: String) {
    guard let item = native.currentItem else { return }
    audioTask?.cancel()
    audioTask = Task {
      do {
        guard let group = try await item.asset.loadMediaSelectionGroup(for: .audible),
          !Task.isCancelled, item === native.currentItem
        else { return }
        if let number = Int(value), group.options.indices.contains(number - 1) {
          item.select(group.options[number - 1], in: group)
        } else {
          item.selectMediaOptionAutomatically(in: group)
        }
        native.isMuted = false
        audio = value
      } catch { trackError = "本地音轨切换失败" }
    }
  }
}

struct OfflineCaptions: View {
  let local: OfflinePlayback
  let index: Int
  let time: Double
  @State private var window: SubtitleWindow?
  var body: some View {
    VStack {
      Spacer()
      let caption = window?.text(at: time) ?? ""
      if !caption.isEmpty {
        CaptionLabel(text: caption)
      }
    }.allowsHitTesting(false).task { window = try? local.subtitleWindow(index) }
  }
}
