#if os(macOS)
  import Foundation

  extension SessionInfo {
    func nativeCaption(_ index: Int) -> String? {
      guard sidecars.indices.contains(index) else { return nil }
      let ext = (sidecars[index] as NSString).pathExtension.lowercased()
      return ["ass", "ssa", "sup", "idx", "mks"].contains(ext) ? ext : nil
    }

    // Use fixed local names for paired VobSub resources. A server-provided
    // filename is display metadata and never a client filesystem path.
    @MainActor func installCaption(
      _ index: Int, ext: String, client: PlaybackClient, mpv: MPV, cached: Data? = nil,
      local: OfflinePlayback? = nil
    )
      async throws
    {
      guard nativeCaption(index) == ext else { throw URLError(.badURL) }
      let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
      let file = directory.appending(path: "subtitle." + ext)
      do {
        if let local {
          let source = try local.graphicFile(index)
          let pair = ext == "idx" ? try local.graphicFile(index, paired: true) : nil
          try await Task.detached {
            try FileManager.default.copyItem(at: source, to: file)
            if let pair {
              try FileManager.default.copyItem(
                at: pair, to: directory.appending(path: "subtitle.sub"))
            }
          }.value
        } else if let cached {
          guard ["ass", "ssa"].contains(ext), (1...(8 << 20)).contains(cached.count) else {
            throw URLError(.cannotDecodeContentData)
          }
          try cached.write(to: file, options: .atomic)
        } else {
          let url = try sidecarURL(index, client: client)
          try await Self.fetchCaption(url, to: file)
          if ext == "idx" {
            try await Self.fetchCaption(
              url.appendingPathExtension("sub"), to: directory.appending(path: "subtitle.sub"))
          }
        }
        for _ in 0..<200 where mpv.number("time-pos") < 0 {
          try await Task.sleep(for: .milliseconds(25))
        }
        try Task.checkCancellation()
        try mpv.addCaption(file, directory: directory)
      } catch {
        try? FileManager.default.removeItem(at: directory)
        throw error
      }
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
#endif
