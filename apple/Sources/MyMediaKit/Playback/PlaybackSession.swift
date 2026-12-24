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

    fileprivate static let players = NSMapTable<UIWindowScene, PlaybackOrientation.Controller>
      .weakToWeakObjects()

    public func application(
      _ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?
    ) -> UIInterfaceOrientationMask {
      guard let scene = window?.windowScene, Self.players.object(forKey: scene) != nil else {
        return .allButUpsideDown
      }
      return .landscape
    }
  }

  // Wait until presentation has finished. A size change or a sheet dismissal
  // must never start another rotation while the player is mounted.
  private struct PlaybackOrientation: UIViewControllerRepresentable {
    final class Controller: UIViewController {
      private weak var scene: UIWindowScene?
      private var restore: UIInterfaceOrientationMask = .portrait

      override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard let window = view.window, let active = window.windowScene, scene == nil else {
          return
        }
        scene = active
        let players = PlaybackAppDelegate.players
        if let existing = players.object(forKey: active) {
          restore = existing.restore
        } else {
          switch active.effectiveGeometry.interfaceOrientation {
          case .landscapeLeft: restore = .landscapeLeft
          case .landscapeRight: restore = .landscapeRight
          default: restore = .portrait
          }
        }
        players.setObject(self, forKey: active)
        window.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
        if !active.effectiveGeometry.interfaceOrientation.isLandscape {
          active.requestGeometryUpdate(.iOS(interfaceOrientations: .landscape))
        }
      }

      func releaseScene() {
        guard let scene, PlaybackAppDelegate.players.object(forKey: scene) === self else { return }
        PlaybackAppDelegate.players.removeObject(forKey: scene)
        Task { @MainActor [weak scene, restore] in
          guard let scene, PlaybackAppDelegate.players.object(forKey: scene) == nil else { return }
          scene.keyWindow?.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
          scene.requestGeometryUpdate(.iOS(interfaceOrientations: restore))
        }
      }
    }

    func makeUIViewController(context: Context) -> Controller { Controller() }
    func updateUIViewController(_ controller: Controller, context: Context) {}
    static func dismantleUIViewController(_ controller: Controller, coordinator: ()) {
      controller.releaseScene()
    }
  }
#endif

struct PhonePlaybackCanvas<Content: View>: View {
  @ViewBuilder let content: Content

  var body: some View {
    content.frame(maxWidth: .infinity, maxHeight: .infinity)
      #if os(iOS) && !targetEnvironment(macCatalyst)
        .background { PlaybackOrientation().allowsHitTesting(false) }
      #endif
  }
}
