import AVFoundation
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

  // The final touch can move past the last onChanged sample before lift-off.
  mutating func release(at position: CGFloat, width: CGFloat, duration: Double) -> Double? {
    guard dragging, width > 0, duration > 0 else { return nil }
    target = Self.seconds(at: position, width: width, duration: duration)
    return edit(false, current: target)
  }

  mutating func edit(_ active: Bool, current: Double) -> Double? {
    guard active || dragging else { return nil }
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
    }.padding(8).playerGlass(in: .rect(cornerRadius: 12))
  }
}

// Serialise thumbnail decoding off the UI actor. Never seek the main decoder
// or contact a server for a downloaded copy.
actor LocalPreview {
  static let shared = LocalPreview()
  func frame(_ file: URL, at time: Double) async -> CGImage? {
    guard file.isFileURL, time.isFinite, time >= 0, !Task.isCancelled else { return nil }
    let generator = AVAssetImageGenerator(asset: AVURLAsset(url: file))
    generator.appliesPreferredTrackTransform = true
    generator.maximumSize = CGSize(width: 320, height: 320)
    return try? await generator.image(at: CMTime(seconds: time, preferredTimescale: 600)).image
  }
}
