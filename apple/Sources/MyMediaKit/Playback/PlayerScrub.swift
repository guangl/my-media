import AVFoundation
import MyMediaUI
import SwiftUI

struct PlayerScrub {
  static func seconds(at position: CGFloat, width: CGFloat, duration: Double) -> Double {
    guard width > 0, duration > 0 else { return 0 }
    return min(1, max(0, position / width)) * duration
  }

  static func precise(
    _ value: DragGesture.Value, width: CGFloat, duration: Double, inset: CGFloat = 0
  ) -> Double {
    let position = adjusted(
      start: value.startLocation.x, position: value.location.x, vertical: value.translation.height)
    return seconds(at: position - inset, width: width, duration: duration)
  }

  static func adjusted(start: CGFloat, position: CGFloat, vertical: CGFloat) -> CGFloat {
    let scale = min(1, max(0.05, 48 / max(48, -vertical)))
    return start + (position - start) * scale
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

  // The preview sits below the header. Reserve its clock, padding and a line of dialogue.
  static func previewHeight(available: CGFloat, clearance: CGFloat) -> CGFloat {
    min(135, max(0, available - clearance - 100))
  }

  @MainActor var feedback: some View { feedback(height: 135) }

  @MainActor func feedback(height: CGFloat) -> some View {
    VStack {
      if height > 0, let localFrame {
        Image(decorative: localFrame, scale: 1).resizable().scaledToFit()
          .frame(width: height * 16 / 9, height: height)
      } else if height > 0, let preview {
        AsyncImage(url: preview) { image in
          image.resizable().scaledToFit()
        } placeholder: {
          MediaLoading()
        }.frame(width: height * 16 / 9, height: height)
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

struct TimelineMarks: View {
  let model: PlayerModel

  var body: some View {
    let duration = max(1, model.info?.duration ?? 0)
    let current = model.current
    let buffered = model.pendingSeek.destination == nil ? min(model.buffer, duration - current) : 0
    let chapters = model.info?.chapters.map(\.seconds) ?? []
    let segments = model.skips.plan?.skippable ?? []
    Canvas { context, size in
      let scale = size.width / duration
      func mark(_ start: Double, _ width: Double, _ color: Color) {
        guard start.isFinite, width.isFinite, start >= 0, width > 0 else { return }
        let rect = CGRect(x: start * scale, y: 0, width: width, height: size.height)
        context.fill(Path(rect), with: .color(color))
      }
      mark(current, buffered * scale, .white.opacity(0.2))
      for segment in segments {
        mark(segment.start, (segment.end - segment.start) * scale, .orange.opacity(0.78))
      }
      for chapter in chapters where chapter > 0 && chapter < duration {
        mark(chapter, 1.5, .black.opacity(0.65))
      }
    }.clipShape(Capsule()).allowsHitTesting(false)
  }
}

extension PlayerScreen {
  var previewPosition: Double? { dragging ? scrub.target : hoverTime }

  func previewScrub(_ time: Double) -> PlayerScrub {
    var sample = scrub
    sample.move(to: time)
    return sample
  }

  func loadPreview(_ info: SessionInfo) async {
    guard let target = previewPosition else {
      scrub.localFrame = nil
      scrub.preview = nil
      return
    }
    if let direct = player.matroska {
      do { try await Task.sleep(for: .milliseconds(140)) } catch { return }
      if let frame = try? await direct.preview(at: target), !Task.isCancelled,
        player.matroska === direct
      {
        scrub.localFrame = frame
        return
      }
      guard !Task.isCancelled else { return }
      scrub.localFrame = nil
    }
    if let file = player.offline?.file {
      do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
      let frame = await LocalPreview.shared.frame(file, at: target)
      if !Task.isCancelled { scrub.localFrame = frame }
    } else if let url = await previewScrub(target).previewURL(client: client, info: info),
      !Task.isCancelled
    {
      scrub.preview = url
    }
  }
}
