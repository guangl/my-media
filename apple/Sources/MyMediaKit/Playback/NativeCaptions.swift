import Foundation

extension SessionInfo {
  func nativeCaption(_ index: Int) -> String? {
    guard sidecars.indices.contains(index) else { return nil }
    let ext = (sidecars[index] as NSString).pathExtension.lowercased()
    return ["ass", "ssa", "sup", "idx", "mks"].contains(ext) ? ext : nil
  }

  @MainActor func bitmapCaption(_ index: Int, client: PlaybackClient, local: OfflinePlayback?)
    async throws -> BitmapCaptions
  {
    let paired = nativeCaption(index) == "idx"
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let file: URL
    let pair: URL?
    if let local {
      file = try local.graphicFile(index)
      pair = paired ? try local.graphicFile(index, paired: true) : nil
    } else {
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
      file = directory.appending(path: "caption")
      pair = paired ? directory.appending(path: "caption.sub") : nil
      let url = try sidecarURL(index, client: client)
      try await Self.fetchCaption(url, to: file)
      if let pair { try await Self.fetchCaption(url.appendingPathExtension("sub"), to: pair) }
    }
    try Task.checkCancellation()
    return try await BitmapCaptions.load(file: file, pair: pair)
  }

  private static func fetchCaption(_ url: URL, to file: URL) async throws {
    let (temporary, response) = try await URLSession.shared.download(from: url)
    guard (response as? HTTPURLResponse)?.statusCode == 200,
      let length = try temporary.resourceValues(forKeys: [.fileSizeKey]).fileSize,
      (1...128 << 20).contains(length)
    else { throw URLError(.badServerResponse) }
    try FileManager.default.moveItem(at: temporary, to: file)
  }
}
