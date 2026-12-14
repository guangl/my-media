#if os(macOS)
  import CoreGraphics
  import Foundation
  import PlayerBridge

  @MainActor
  final class MPV {
    private let handle: OpaquePointer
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
    isolated deinit { mm_destroy(handle) }
    func set(_ key: String, _ value: String) { mm_set(handle, key, value) }
    func number(_ key: String) -> Double { mm_get(handle, key) }
    func load(_ url: URL, start: Double) throws {
      guard mm_open(handle, url.absoluteString, start) >= 0 else { throw URLError(.cannotOpenFile) }
    }
    func seek(_ time: Double) { mm_seek(handle, time) }
    func step(_ direction: Int) { mm_step(handle, Int32(direction)) }
    func frame() -> CGImage? {
      guard mm_dirty(handle) != 0 else { return nil }
      let width = 1280
      let height = 720
      var pixels = Data(count: width * height * 4)
      let result = pixels.withUnsafeMutableBytes { buffer in
        mm_render(handle, Int32(width), Int32(height), buffer.baseAddress)
      }
      guard result >= 0, let source = CGDataProvider(data: pixels as CFData) else { return nil }
      return CGImage(
        width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
        bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
        provider: source,
        decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
  }
#endif
