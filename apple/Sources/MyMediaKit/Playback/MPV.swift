#if os(macOS)
  import CoreGraphics
  import Foundation
  import PlayerBridge

  @MainActor
  final class MPV {
    private let handle: OpaquePointer
    private var detector = BarDetector()
    private var pausedRedraw: ContinuousClock.Instant?
    private var measured = Date.distantPast
    var automaticCrop = false
    var lastDisplayTick: ContinuousClock.Instant?
    init?(muted: Bool = false) {
      let options: [String?] = [
        ProcessInfo.processInfo.environment["MYMEDIA_LIBMPV"],
        Bundle.main.privateFrameworksURL?.appending(path: "libmpv.2.dylib").path,
        "/opt/homebrew/lib/libmpv.2.dylib", "/usr/local/lib/libmpv.2.dylib",
      ]
      for case let path? in options where path.hasPrefix("/") {
        if let ptr = mm_create(path, muted ? 1 : 0) {
          handle = ptr
          return
        }
      }
      return nil
    }
    private var captionDirectory: URL?
    private var captionTrack: String?
    isolated deinit {
      mm_destroy(handle)
      if let captionDirectory { try? FileManager.default.removeItem(at: captionDirectory) }
    }

    func removeCaption() {
      guard let directory = captionDirectory else { return }
      if let captionTrack, text("sid") == captionTrack, text("current-tracks/sub/external") == "yes"
      {
        _ = mm_caption(handle, nil)
      }
      try? FileManager.default.removeItem(at: directory)
      captionDirectory = nil
      captionTrack = nil
    }

    func addCaption(_ file: URL, directory: URL) throws {
      removeCaption()
      guard mm_caption(handle, file.path) >= 0 else { throw URLError(.cannotDecodeContentData) }
      captionDirectory = directory
      captionTrack = text("sid")
    }

    func set(_ key: String, _ value: String) { mm_set(handle, key, value) }
    func text(_ key: String) -> String? {
      var bytes = [CChar](repeating: 0, count: 256)
      guard mm_text(handle, key, &bytes, 256) != 0 else { return nil }
      return bytes.withUnsafeBufferPointer { buffer in
        buffer.baseAddress.flatMap { String(validatingCString: $0) }
      }
    }
    func number(_ key: String) -> Double { mm_get(handle, key) }
    func audioFiles(_ urls: [URL]) throws {
      guard mm_audio_file(handle, nil) >= 0 else { throw URLError(.cannotOpenFile) }
      for url in urls where mm_audio_file(handle, url.absoluteString) < 0 {
        throw URLError(.cannotOpenFile)
      }
    }
    func load(_ url: URL, start: Double) throws {
      removeCaption()
      pausedRedraw = nil
      guard mm_open(handle, url.absoluteString, start) >= 0 else { throw URLError(.cannotOpenFile) }
    }
    func seek(_ time: Double) {
      mm_seek(handle, time)
      // A paused seek can deliver the video frame before libass has drawn
      // the overlay. libmpv may not send another frame notification.
      pausedRedraw = text("pause") == "yes" ? .now + .milliseconds(100) : nil
    }
    func step(_ direction: Int) { mm_step(handle, Int32(direction)) }
    func frame() -> CGImage? {
      if mm_dirty(handle) != 0 {
        if pausedRedraw != nil { pausedRedraw = .now + .milliseconds(100) }
      } else {
        guard let deadline = pausedRedraw, .now >= deadline else { return nil }
        pausedRedraw = nil
        guard text("pause") == "yes" else { return nil }
      }
      let width = 1280
      let height = 720
      var pixels = Data(count: width * height * 4)
      let result = pixels.withUnsafeMutableBytes { buffer in
        mm_render(handle, Int32(width), Int32(height), buffer.baseAddress)
      }
      guard result >= 0, let source = CGDataProvider(data: pixels as CFData) else { return nil }
      if automaticCrop, Date().timeIntervalSince(measured) > 0.5 {
        detector.update(BlackBars.measure(pixels, width: width, height: height))
        measured = Date()
      }
      let color = FrameColor(
        primaries: text("video-out-params/primaries"), transfer: text("video-out-params/gamma"))
      guard let space = CGColorSpace(name: color.name),
        let image = CGImage(
          width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
          bytesPerRow: width * 4, space: space,
          bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
          provider: source,
          decode: nil, shouldInterpolate: true, intent: .defaultIntent)
      else { return nil }
      return color.mapped(
        automaticCrop ? detector.bars.crop(image) : image,
        peak: color.hdr ? number("video-out-params/sig-peak") : 0)
    }
  }
#endif
