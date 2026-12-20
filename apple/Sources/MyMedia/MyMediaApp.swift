import MyMediaKit
import SwiftUI

#if os(iOS)
  import CoreSpotlight
#endif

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
    @State private var activities = ActivityPresenter()
    @Environment(\.scenePhase) private var phase
    @AppStorage("liveActivities") private var live = true
    @AppStorage("hideLiveTitles") private var hideTitles = false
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
      #else
        .onAppear { activities.start() }
        .onChange(of: phase) { if phase == .active { activities.activate() } }
        .onChange(of: live) { activities.activate() }
        .onChange(of: hideTitles) { activities.activate() }
        .onContinueUserActivity(CSSearchableItemActionType) { activity in
          if let id = activity.userInfo?[CSSearchableItemActivityIdentifier] as? String,
            UUID(uuidString: id) != nil
          {
            PhoneActions.shared.open(.item(id))
          }
        }
        .onOpenURL { url in
          if url.scheme == "mymedia", url.host == "search" {
            PhoneActions.shared.open(.search(""))
          }
          if url.scheme == "mymedia", url.host == "downloads" {
            PhoneActions.shared.open(.downloads)
          }
        }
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
