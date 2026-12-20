import PlayerBridge
import SwiftUI

struct PlayerScrub {
  static func seconds(at position: CGFloat, width: CGFloat, duration: Double) -> Double {
    guard width > 0, duration > 0 else { return 0 }
    return min(1, max(0, position / width)) * duration
  }

  private(set) var dragging = false
  private(set) var target = 0.0
  var preview: URL?
  var localFrame: CGImage?

  func position(current: Double) -> Double { dragging ? target : current }

  mutating func move(to value: Double) {
    target = value
    dragging = true
  }

  mutating func edit(_ active: Bool, current: Double) -> Double? {
    if active && !dragging { target = current }
    dragging = active
    if active { return nil }
    preview = nil
    localFrame = nil
    return target
  }

  func previewURL(client: PlaybackClient, info: SessionInfo) async -> URL? {
    guard dragging, let url = try? client.mediaURL(info) else { return nil }
    do { try await Task.sleep(for: .milliseconds(140)) } catch { return nil }
    return url.deletingLastPathComponent().appending(path: "\(Int(target)).jpg")
  }

  @MainActor var feedback: some View {
    VStack {
      if let localFrame {
        Image(decorative: localFrame, scale: 1).resizable().scaledToFit()
          .frame(width: 180, height: 102)
      } else if let preview {
        AsyncImage(url: preview) { image in
          image.resizable().scaledToFit()
        } placeholder: {
          ProgressView()
        }.frame(width: 180, height: 102)
      }
      Text(clockText(target)).monospacedDigit()
    }.padding(8).background(.ultraThinMaterial, in: .rect(cornerRadius: 12))
  }
}

#if os(macOS)
  // Serialise thumbnail decoding off the UI actor. Never seek the main decoder
  // or contact a server for a downloaded copy.
  actor LocalPreview {
    static let shared = LocalPreview()
    func frame(_ file: URL, at time: Double) async -> CGImage? {
      guard file.isFileURL, time.isFinite, time >= 0, !Task.isCancelled,
        let decoder = mm_create(1)
      else { return nil }
      defer { mm_destroy(decoder) }
      mm_set(decoder, "audio", "no")
      mm_set(decoder, "sid", "no")
      mm_set(decoder, "pause", "yes")
      guard mm_open(decoder, file.path, time) >= 0 else { return nil }
      for _ in 0..<100 {
        if Task.isCancelled { return nil }
        if mm_dirty(decoder) != 0 {
          let width = mm_get(decoder, "dwidth")
          let height = mm_get(decoder, "dheight")
          let ratio = height / width
          if width > 0, ratio.isFinite, ratio > 0, ratio < 10 {
            let w = 320
            let h = min(480, max(1, Int(320 * ratio)))
            var data = Data(count: w * h * 4)
            let code = data.withUnsafeMutableBytes { bytes in
              mm_render(decoder, Int32(w), Int32(h), 0, bytes.baseAddress)
            }
            if code >= 0, let provider = CGDataProvider(data: data as CFData) {
              return CGImage(
                width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
                provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
            }
          }
        }
        try? await Task.sleep(for: .milliseconds(10))
      }
      return nil
    }
  }
#endif
