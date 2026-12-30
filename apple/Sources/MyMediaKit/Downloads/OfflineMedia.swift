import Foundation
import MediaTransferCore
import SwiftData
import SwiftProtobuf

extension OfflineCopy {
  func cacheVersions(_ report: Versions, anchor: Clip) {
    guard item == anchor.id, !anchor.revision.isEmpty,
      report.versions.contains(where: { $0.id == item && $0.revision == anchor.revision })
    else {
      alternateVersions = nil
      return
    }
    var revisions = [String: String]()
    for file in report.versions where file.id != item && !file.revision.isEmpty {
      revisions[file.id] = file.revision
    }
    alternateVersions = revisions.isEmpty ? nil : try? JSONEncoder().encode(revisions)
  }

  func offlineSkips(duration: Double) -> EpisodeSkips? {
    guard let skipSnapshot, let clip, clip.id == item,
      let plan = try? JSONDecoder().decode(EpisodeSkips.self, from: skipSnapshot),
      plan.matches(clip, duration: duration)
    else { return nil }
    return plan
  }

  func saveSkips(_ plan: EpisodeSkips?) {
    if let plan { skipSnapshot = try? JSONEncoder().encode(plan) }
  }
}

extension DownloadStore {
  func isDownloaded(_ server: String, item: String) -> Bool {
    guard let row = try? lookup(server, item: item) else { return false }
    return isDownloaded(row)
  }

  func isDownloaded(_ row: OfflineCopy) -> Bool {
    guard row.ready, let info = row.info, !info.session.isEmpty, info.duration > 0 else {
      return false
    }
    return localFile(row) != nil
  }

  func preferredLocal(_ server: String, for clip: Clip) -> Clip? {
    if isDownloaded(server, item: clip.id) { return clip }
    // A series/work key alone cannot distinguish different edits of one episode.
    guard !clip.libraryID.isEmpty, !clip.revision.isEmpty else { return nil }
    let request = FetchDescriptor<OfflineCopy>(
      predicate: #Predicate { $0.server == server && $0.alternateVersions != nil },
      sortBy: [SortDescriptor(\.size, order: .reverse), SortDescriptor(\.item)])
    guard let copies = try? context.fetch(request) else { return nil }
    for copy in copies {
      guard let bytes = copy.alternateVersions,
        let revisions = try? JSONDecoder().decode([String: String].self, from: bytes),
        revisions[clip.id] == clip.revision, let other = copy.clip,
        other.libraryID == clip.libraryID, other.season == clip.season,
        other.episode == clip.episode,
        isDownloaded(server, item: copy.item)
      else { continue }
      return other
    }
    return nil
  }

  func removeCompanions(_ row: OfflineCopy) throws {
    for index in 0..<32 {
      let subtitle = sidecar(row, index: index)
      var resources = [subtitle, subtitle.appendingPathExtension("sub")]
      if index < 8 { resources.append(localAudio(row, index: index)) }
      for resource in resources where FileManager.default.fileExists(atPath: resource.path) {
        try FileManager.default.removeItem(at: resource)
      }
    }
  }

  var available: Int64? {
    (try? directory.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]))?
      .volumeAvailableCapacityForImportantUsage
  }

  func sidecar(_ row: OfflineCopy, index: Int) -> URL {
    directory.appending(path: row.key.uuidString + "-sub-\(index)")
  }

  func localAudio(_ row: OfflineCopy, index: Int) -> URL {
    directory.appending(path: row.key.uuidString + "-audio-\(index)")
  }

  private nonisolated static func downloadCompanion(
    _ url: URL, to target: URL, maximum: Int64
  ) async throws {
    try Task.checkCancellation()
    let (file, response) = try await URLSession.shared.download(from: url)
    _ = try MediaTransfer.checkedResponse(response, status: 200)
    let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
    guard size > 0, size <= maximum,
      response.expectedContentLength < 0 || response.expectedContentLength == size
    else { throw URLError(.badServerResponse) }
    try Task.checkCancellation()
    let manager = FileManager.default
    if manager.fileExists(atPath: target.path) {
      _ = try manager.replaceItemAt(target, withItemAt: file)
    } else {
      try manager.moveItem(at: file, to: target)
    }
  }

  func localFile(_ row: OfflineCopy) -> URL? {
    guard row.ready, !row.needsConversion, let file = try? row.file(in: directory),
      let disk = try? file.resourceValues(forKeys: [
        .fileSizeKey, .isSymbolicLinkKey, .isRegularFileKey,
      ]),
      disk.isSymbolicLink != true, disk.isRegularFile == true,
      Int64(disk.fileSize ?? -1) == row.size
    else { return nil }
    return file
  }

  private func downloadSkips(_ clip: Clip?, server: String, duration: Double) async -> EpisodeSkips?
  {
    guard let clip else { return nil }
    return try? await PlaybackClient(address: server).episodeSkips(
      clip, duration: duration, timeout: 2)
  }

  private func downloadPoster(_ clip: Clip?, server: String) async -> Data? {
    guard let clip, clip.thumbnail.hasPrefix("/images/"), let base = URL(string: server) else {
      return nil
    }
    let request = URLRequest(
      url: base.appending(path: clip.artwork(width: 480)), timeoutInterval: 3)
    guard let (data, response) = try? await URLSession.shared.data(for: request),
      (response as? HTTPURLResponse)?.statusCode == 200, data.count <= 8 << 20
    else { return nil }
    return data
  }

  private func downloadVersions(_ clip: Clip?, server: String) async -> Versions? {
    guard let clip, !clip.revision.isEmpty else { return nil }
    return try? await Versions.read(
      server, library: clip.libraryID, item: clip.id, rate: 0, timeout: 3)
  }

  private func downloadCaptions(_ row: OfflineCopy, info: SessionInfo, url: URL) async throws {
    let base = url.deletingLastPathComponent()
    try await withThrowingTaskGroup(of: Void.self) { group in
      for index in info.sidecars.indices {
        guard let format = info.captionFormat(index) else { throw URLError(.badServerResponse) }
        if index >= 4 { try await group.next() }
        try Task.checkCancellation()
        let target = base.appending(path: "sidecar-\(index)")
        let file = sidecar(row, index: index)
        let maximum = Int64(format.fileLimit)
        let paired = format == .vobSub
        group.addTask {
          try await Self.downloadCompanion(target, to: file, maximum: maximum)
          if paired {
            try await Self.downloadCompanion(
              target.appendingPathExtension("sub"), to: file.appendingPathExtension("sub"),
              maximum: 128 << 20)
          }
        }
      }
      for try await _ in group {}
    }
  }

  func companions(_ row: OfflineCopy, info: SessionInfo, url: URL) async throws {
    guard info.sidecars.count <= 32, info.externalAudio.count <= 8 else {
      throw URLError(.badServerResponse)
    }
    let clip = row.clip
    let address = row.server
    async let skips = downloadSkips(clip, server: address, duration: info.duration)
    async let poster = downloadPoster(clip, server: address)
    async let versions = downloadVersions(clip, server: address)
    try await downloadCaptions(row, info: info, url: url)
    for (index, audio) in info.companionURLs(for: url).enumerated() {
      try await Self.downloadCompanion(audio, to: localAudio(row, index: index), maximum: 16 << 30)
    }
    let (art, plan, report) = await (poster, skips, versions)
    try Task.checkCancellation()
    if let art { row.poster = art }
    // A transient failure on resume must not discard the same file's snapshot.
    row.saveSkips(plan)
    if let clip, let report { row.cacheVersions(report, anchor: clip) }
    var saved = info
    saved.url = ""
    row.playback = try saved.serializedData()
    try context.save()
  }
}

extension DownloadStore {
  // The session used to download a file can predate a seek on another device.
  // Keep offline starts responsive when the library is unreachable.
  func refreshCopy(_ server: String, item: String) async {
    guard isDownloaded(server, item: item) else { return }
    let catalog = CatalogClient(server, timeout: 0.7)
    try? await refreshPositions(server, item: item, fetch: catalog.clips)
  }

  // A successful upload can still lose to a later viewing session on another device.
  // Read the authoritative position without opening another playback session.
  func refreshPositions(
    _ address: String, item: String? = nil, journal: ProgressJournal = .shared,
    marks: OfflineMarks = .shared,
    fetch: ([String]) async throws -> [Clip]
  ) async throws {
    let pending = Set(
      journal.pending(address).values.compactMap {
        (try? WatchRequest(serializedBytes: $0))?.itemID
      })
    var offset = 0
    while !Task.isCancelled {
      let page: [OfflineCopy]
      if let item {
        guard let row = try lookup(address, item: item) else { return }
        page = [row]
      } else {
        page = try rows(address, offset: offset)
      }
      let candidates = page.filter {
        $0.ready && playing[$0.key] == nil && !pending.contains($0.item)
          && marks.value(address, item: $0.item) == nil
      }
      if !candidates.isEmpty {
        let before = revision
        let clips = try await fetch(candidates.map(\.item))
        // A local checkpoint, mark or deletion may have happened during the request.
        guard !Task.isCancelled, before == revision else { return }
        var changed = false
        for clip in clips where clip.hasProgress {
          guard let row = candidates.first(where: { $0.item == clip.id }),
            playing[row.key] == nil, marks.value(address, item: row.item) == nil,
            clip.progress.position.isFinite, clip.progress.position >= 0
          else { continue }
          let position = min(row.duration, clip.progress.position)
          if row.position != position || row.watched != clip.progress.watched {
            row.position = position
            row.watched = clip.progress.watched
            changed = true
          }
        }
        if changed { persist() }
      }
      guard page.count == 50 else { return }
      offset += page.count
    }
  }
}
