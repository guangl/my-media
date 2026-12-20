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

    fileprivate static let playing = NSHashTable<UIWindowScene>.weakObjects()

    public func application(
      _ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?
    ) -> UIInterfaceOrientationMask {
      guard let scene = window?.windowScene, Self.playing.contains(scene) else {
        return .allButUpsideDown
      }
      return .landscape
    }
  }

  // System menus, sheets and AirPlay use the scene's orientation, not a view transform.
  struct PlaybackOrientation: UIViewRepresentable {
    final class Anchor: UIView {
      private weak var scene: UIWindowScene?
      private var restore: UIInterfaceOrientationMask = .portrait

      override func didMoveToWindow() {
        super.didMoveToWindow()
        guard let window, let current = window.windowScene, current !== scene else { return }
        releaseScene()
        scene = current
        switch current.effectiveGeometry.interfaceOrientation {
        case .landscapeLeft: restore = .landscapeLeft
        case .landscapeRight: restore = .landscapeRight
        default: restore = .portrait
        }
        PlaybackAppDelegate.playing.add(current)
        window.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
        current.requestGeometryUpdate(.iOS(interfaceOrientations: .landscape))
      }

      func releaseScene() {
        guard let scene else { return }
        self.scene = nil
        PlaybackAppDelegate.playing.remove(scene)
        scene.keyWindow?.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: restore))
      }
    }

    func makeUIView(context: Context) -> Anchor { Anchor() }
    func updateUIView(_ view: Anchor, context: Context) {}
    static func dismantleUIView(_ view: Anchor, coordinator: ()) { view.releaseScene() }
  }
#endif
