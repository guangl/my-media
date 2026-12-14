import Foundation
import SwiftProtobuf

extension DownloadStore {
  var available: Int64? {
    (try? directory.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]))?
      .volumeAvailableCapacityForImportantUsage
  }

  func sidecar(_ row: OfflineCopy, index: Int) -> URL {
    directory.appending(path: row.key.uuidString + "-sub-\(index)")
  }

  func localFile(_ row: OfflineCopy) -> URL? {
    guard row.ready, let file = try? row.file(in: directory),
      let disk = try? file.resourceValues(forKeys: [
        .fileSizeKey, .isSymbolicLinkKey, .isRegularFileKey,
      ]),
      disk.isSymbolicLink != true, disk.isRegularFile == true,
      Int64(disk.fileSize ?? -1) == row.size
    else { return nil }
    return file
  }

  func companions(_ row: OfflineCopy, info: SessionInfo, url: URL) async throws {
    guard info.sidecars.count <= 32 else { throw URLError(.badServerResponse) }
    for index in info.sidecars.indices {
      let target = url.deletingLastPathComponent().appending(path: "sidecar-\(index)")
      let (data, response) = try await URLSession.shared.data(from: target)
      guard (response as? HTTPURLResponse)?.statusCode == 200, data.count <= 8 << 20 else {
        throw URLError(.badServerResponse)
      }
      try data.write(to: sidecar(row, index: index), options: .atomic)
    }
    if let clip = row.clip, clip.thumbnail.hasPrefix("/images/"),
      let server = URL(string: row.server),
      let (data, response) = try? await URLSession.shared.data(
        from: server.appending(path: clip.thumbnail)),
      (response as? HTTPURLResponse)?.statusCode == 200, data.count <= 8 << 20
    {
      row.poster = data
    }
    var saved = info
    saved.url = ""
    row.playback = try saved.serializedData()
    try context.save()
  }
}
