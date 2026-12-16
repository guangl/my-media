import SwiftUI

struct PlayerScrub {
  static func seconds(at position: CGFloat, width: CGFloat, duration: Double) -> Double {
    guard width > 0, duration > 0 else { return 0 }
    return min(1, max(0, position / width)) * duration
  }

  private(set) var dragging = false
  private(set) var target = 0.0
  var preview: URL?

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
    return target
  }

  func previewURL(client: PlaybackClient, info: SessionInfo) async -> URL? {
    guard dragging, let url = try? client.mediaURL(info) else { return nil }
    do { try await Task.sleep(for: .milliseconds(140)) } catch { return nil }
    return url.deletingLastPathComponent().appending(path: "\(Int(target)).jpg")
  }

  @MainActor var feedback: some View {
    VStack {
      if let preview {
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
