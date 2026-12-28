import MyMediaKit
import SwiftUI

#if os(iOS)
  import CoreSpotlight
#endif

#if os(macOS)
  import AppKit

  @MainActor final class MacAppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
      NSWindow.allowsAutomaticWindowTabbing = false
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
      simplifyMenus()
      NotificationCenter.default.addObserver(
        self, selector: #selector(updateFocus(_:)),
        name: NSWindow.didUpdateNotification, object: nil)
    }

    // Identify system menus by action, independent of the macOS display language.
    private func simplifyMenus() {
      for item in NSApp.mainMenu?.items ?? [] {
        guard let menu = item.submenu else { continue }
        if menu.items.contains(where: {
          $0.action == #selector(NSWindow.performClose(_:))
            || $0.action == #selector(NSText.cut(_:))
        }) {
          item.isHidden = true
          item.allowsKeyEquivalentWhenHidden = true
        }
      }
    }

    // Toolbar items live outside the SwiftUI content tree.
    @objc private func updateFocus(_ notification: Notification) {
      guard let window = notification.object as? NSWindow, window.isKeyWindow else { return }
      if window.tabbingMode != .disallowed { window.tabbingMode = .disallowed }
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
    @AppStorage("playbackLiveActivity") private var playbackLive = false
    @AppStorage("liveActivities") private var live = true
    @AppStorage("hideLiveTitles") private var hideTitles = false
    @UIApplicationDelegateAdaptor(PlaybackAppDelegate.self) private var appDelegate
  #else
    @NSApplicationDelegateAdaptor(MacAppDelegate.self) private var appDelegate
  #endif
  @AppStorage("server") private var server = ""
  var body: some Scene {
    #if os(macOS)
      Window(MediaIdentity.name, id: "main") { content }
        .commands { MediaCommands() }
      PlaybackScene()
    #else
      WindowGroup { content }
    #endif
  }

  private var content: some View {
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
      .onChange(of: playbackLive) { activities.activate() }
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
  private var tabs: some View {
    MediaShell(address: server).id(server)
  }
}
