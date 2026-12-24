import SwiftUI

#if os(iOS)
  import UIKit
#endif

// SwiftUI may build a navigation destination many times before presenting it.
// Only the state retained by the mounted screen should allocate a player.
@MainActor final class PlaybackSession {
  private let client: PlaybackClient
  private(set) var model: PlayerModel?

  init(client: PlaybackClient, model: PlayerModel? = nil) {
    self.client = client
    self.model = model
  }

  func resolve() -> PlayerModel {
    if let model { return model }
    let player = PlayerModel(client: client)
    model = player
    return player
  }
}

#if os(iOS)

  @MainActor public final class PlaybackAppDelegate: NSObject, UIApplicationDelegate {
    public func application(
      _ application: UIApplication,
      handleEventsForBackgroundURLSession identifier: String,
      completionHandler: @escaping () -> Void
    ) {
      guard identifier == BackgroundTransfer.identifier else {
        completionHandler()
        return
      }
      BackgroundTransfer.shared.restore(completion: completionHandler)
    }
  }
#endif

// Keep one player mounted across size changes. Never request a scene rotation
// from a view lifecycle callback, including when portrait lock is enabled.
struct PhonePlaybackLayout {
  let window: CGSize

  var rotated: Bool { window.height > window.width }
  var canvas: CGSize {
    rotated ? CGSize(width: window.height, height: window.width) : window
  }
}

struct PhonePlaybackCanvas<Content: View>: View {
  @ViewBuilder let content: Content

  var body: some View {
    GeometryReader { proxy in
      let layout = PhonePlaybackLayout(window: proxy.size)
      content
        .frame(width: layout.canvas.width, height: layout.canvas.height)
        .rotationEffect(.degrees(layout.rotated ? 90 : 0))
        .position(x: proxy.size.width / 2, y: proxy.size.height / 2)
    }
  }
}
