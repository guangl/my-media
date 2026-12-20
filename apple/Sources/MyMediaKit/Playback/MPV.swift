import CoreGraphics
import Foundation
import PlayerBridge

@MainActor
final class MPV {
  private let handle: OpaquePointer
  private var detector = BarDetector()
  private var pausedRedraw: ContinuousClock.Instant?
  private var remainingRedraws = 0
  private var measured = Date.distantPast
  var automaticCrop = false
  var lastDisplayTick: ContinuousClock.Instant?
  init?(muted: Bool = false) {
    #if os(iOS)
      guard let ptr = mm_create("", muted ? 1 : 0) else { return nil }
      handle = ptr
    #else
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
    #endif
  }
  private var captionDirectory: URL?
  private var captionTrack: String?
  // The last owner hands off the handle exactly once. Codec shutdown can block
  // while network reads finish, so keep it off the navigation animation path.
  private struct Shutdown: @unchecked Sendable {
    let handle: OpaquePointer
    let directory: URL?
    func run() {
      mm_destroy(handle)
      if let directory { try? FileManager.default.removeItem(at: directory) }
    }
  }

  isolated deinit {
    let shutdown = Shutdown(handle: handle, directory: captionDirectory)
    #if os(macOS)
      DispatchQueue.global(qos: .utility).async { shutdown.run() }
    #else
      shutdown.run()
    #endif
  }

  func removeCaption() {
    guard let directory = captionDirectory else { return }
    if let captionTrack, text("sid") == captionTrack, text("current-tracks/sub/external") == "yes" {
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
    // libass can finish drawing the overlay after the final paused frame notification.
    // Keep a bounded fallback for late subtitle rasterization on loaded machines.
    remainingRedraws = 3
    pausedRedraw = text("pause") == "yes" ? .now + .milliseconds(100) : nil
  }
  func step(_ direction: Int) { mm_step(handle, Int32(direction)) }
  static func raster(view: CGSize, video: CGSize) -> (Int, Int) {
    guard
      [view.width, view.height, video.width, video.height].allSatisfy({
        $0.isFinite && $0 >= 1 && $0 <= 65536
      })
    else { return (1280, 720) }
    let scale = min(
      1, view.width / video.width, view.height / video.height,
      sqrt(33_177_600 / (video.width * video.height)))
    // Keep each row aligned for the software renderer.
    let width = max(4, Int(video.width * scale / 4) * 4)
    let height = max(
      1, min(33_177_600 / width, Int((CGFloat(width) * video.height / video.width).rounded())))
    return (width, height)
  }

  static func needsWidePixels(format: String, transfer: String?) -> Bool {
    if transfer == "pq" || transfer == "hlg" { return true }
    // NV12 and NV16 describe 8-bit chroma layouts, not component depths.
    if ["nv12", "nv16"].contains(format) { return false }
    return ["10", "12", "14", "16"].contains(where: format.contains)
  }

  func frame(view: CGSize = .zero) -> CGImage? {
    if mm_dirty(handle) != 0 {
      if pausedRedraw != nil { pausedRedraw = .now + .milliseconds(100) }
    } else {
      guard let deadline = pausedRedraw, .now >= deadline else { return nil }
      guard text("pause") == "yes" else {
        pausedRedraw = nil
        return nil
      }
      remainingRedraws -= 1
      pausedRedraw = remainingRedraws > 0 ? .now + .milliseconds(300) : nil
    }
    let (width, height) = Self.raster(
      view: view, video: CGSize(width: number("dwidth"), height: number("dheight")))
    let format = text("video-params/pixelformat") ?? ""
    let wide = Self.needsWidePixels(format: format, transfer: text("video-out-params/gamma"))
    let stride = wide ? 8 : 4
    var pixels = Data(count: width * height * stride)
    let result = pixels.withUnsafeMutableBytes { buffer in
      mm_render(handle, Int32(width), Int32(height), wide ? 1 : 0, buffer.baseAddress)
    }
    guard result >= 0, let source = CGDataProvider(data: pixels as CFData) else { return nil }
    if automaticCrop, Date().timeIntervalSince(measured) > 0.5 {
      detector.update(BlackBars.measure(pixels, width: width, height: height, wide: wide))
      measured = Date()
    }
    let color = FrameColor(
      primaries: text("video-out-params/primaries"), transfer: text("video-out-params/gamma"))
    guard let space = CGColorSpace(name: color.name),
      let image = CGImage(
        width: width, height: height, bitsPerComponent: wide ? 16 : 8, bitsPerPixel: stride * 8,
        bytesPerRow: width * stride, space: space,
        bitmapInfo: CGBitmapInfo(
          rawValue: CGImageAlphaInfo.noneSkipLast.rawValue
            | (wide ? CGBitmapInfo.byteOrder16Little.rawValue : 0)),
        provider: source,
        decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    else { return nil }
    return color.mapped(
      automaticCrop ? detector.bars.crop(image) : image,
      peak: color.hdr ? number("video-out-params/sig-peak") : 0)
  }
}
