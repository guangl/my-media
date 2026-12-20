import MyMediaKit
import SwiftUI

#if os(macOS)
  import AppKit

  @MainActor final class MacAppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
      NotificationCenter.default.addObserver(
        self, selector: #selector(updateFocus(_:)),
        name: NSWindow.didUpdateNotification, object: nil)
    }

    // Toolbar items live outside the SwiftUI content tree.
    @objc private func updateFocus(_ notification: Notification) {
      guard let window = notification.object as? NSWindow, window.isKeyWindow else { return }
      var current = window.firstResponder as? NSView
      while let view = current {
        if view.focusRingType != .none { view.focusRingType = .none }
        current = view.superview
      }
    }
  }
#endif

@main struct MyMediaApp: App {
  #if os(iOS)
    @UIApplicationDelegateAdaptor(PlaybackAppDelegate.self) private var appDelegate
  #else
    @NSApplicationDelegateAdaptor(MacAppDelegate.self) private var appDelegate
  #endif
  @AppStorage("server") private var server = ""
  var body: some Scene {
    WindowGroup {
      Group {
        if server.isEmpty {
          #if os(macOS)
            MacWelcome()
          #else
            PhoneWelcome()
          #endif
        } else {
          #if os(iOS) && DEBUG
            if ProcessInfo.processInfo.environment["MYMEDIA_PROBE_ITEM"] != nil {
              MediaHome(address: server)
            } else {
              tabs
            }
          #else
            tabs
          #endif
        }
      }
      #if os(macOS)
        .focusEffectDisabled()
      #endif
    }
    #if os(macOS)
      .commands { MediaCommands() }
    #endif
  }
  private var tabs: some View {
    MediaShell(address: server).id(server)
  }
}
