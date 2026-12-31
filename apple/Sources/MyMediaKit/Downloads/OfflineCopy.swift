import Foundation
import SwiftData
import SwiftProtobuf

@Model
final class OfflineCopy {
  #Index<OfflineCopy>([\.server, \.item], [\.server, \.title])
  @Attribute(.unique) var key: UUID
  var server: String
  var item: String
  var title: String
  var suffix: String
  var tag = ""
  var size: Int64 = 0
  var received: Int64 = 0
  var priority = 0.0
  var queued = false
  var problem = ""
  var metadata = Data()
  var playback = Data()
  var skipSnapshot: Data?
  // Server-confirmed alternate file IDs and revisions for this particular cut.
  var alternateVersions: Data?
  @Attribute(.externalStorage) var poster: Data?
  var clip: Clip? { try? Clip(serializedBytes: metadata) }
  var playbackClip: Clip? {
    guard var item = clip else { return nil }
    guard item.hasProgress || watched || position > 0 else { return item }
    item.progress.itemID = item.id
    item.progress.duration = duration
    item.progress.position = position
    item.progress.watched = watched
    return item
  }
  var info: SessionInfo? { try? SessionInfo(serializedBytes: playback) }
  var watched = false
  var position = 0.0
  var duration = 0.0
  var ready: Bool { size > 0 && received == size }

  init(server: String, clip: Clip) {
    key = UUID()
    self.server = server
    metadata = (try? clip.serializedData()) ?? Data()
    item = clip.id
    title = clip.display
    if clip.hasProgress {
      watched = clip.progress.watched
      if clip.progress.position.isFinite { position = max(0, clip.progress.position) }
    }
    suffix = URL(fileURLWithPath: clip.path).pathExtension.lowercased()
  }

  func restartTransfer(tag: String, size: Int64, info: SessionInfo) {
    // A download session reports zero for completed movies. Only use it to
    // seed an empty copy. A changed ETag invalidates bytes, not watch state.
    if self.tag.isEmpty && !watched && position == 0 && clip?.hasProgress != true {
      position = info.position
    }
    received = 0
    self.tag = tag
    skipSnapshot = nil
    alternateVersions = nil
    self.size = size
    duration = info.duration
  }

  var needsConversion: Bool { !["mov", "m4v", "mp4"].contains(suffix) }

  // A partial replacement must not discard the user's previous offline copy.
  func previousContainer(in directory: URL) -> URL? {
    guard suffix == "mp4", let clip else { return nil }
    let old = URL(fileURLWithPath: clip.path).pathExtension.lowercased()
    guard !old.isEmpty, old != suffix, old.count <= 8,
      old.allSatisfy({ $0.isLetter || $0.isNumber })
    else { return nil }
    return directory.appending(path: key.uuidString + "." + old)
  }

  func file(in directory: URL) throws -> URL {
    var formats = ["mov", "mp4", "m4v"]
    formats += [
      "mkv", "avi", "webm", "ts", "m2ts", "mpg", "mpeg", "flv", "wmv", "iso", "m2v", "vob", "h264",
      "264", "hevc", "h265", "265",
    ]
    guard formats.contains(suffix) else { throw URLError(.unsupportedURL) }
    return directory.appending(path: key.uuidString + "." + suffix)
  }
}

extension OfflineCopy {
  var downloadCaption: String {
    let bytes = ByteCountFormatter.string(fromByteCount: received, countStyle: .file)
    guard let clip, !clip.episode.isEmpty, !clip.series.isEmpty else { return bytes }
    let episode = clip.season.isEmpty ? "第 \(clip.episode) 集" : "S\(clip.season) E\(clip.episode)"
    return episode + " · " + bytes
  }
}
