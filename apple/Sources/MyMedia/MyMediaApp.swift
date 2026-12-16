import MyMediaKit
import SwiftUI

@main struct MyMediaApp: App {
  #if os(iOS)
    @UIApplicationDelegateAdaptor(PlaybackAppDelegate.self) private var appDelegate
  #endif
  @AppStorage("server") private var server = ""
  var body: some Scene {
    WindowGroup {
      if server.isEmpty {
        #if os(macOS)
          MacWelcome()
        #else
          ConnectionView()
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
  }
  private var tabs: some View {
    MediaShell(address: server).id(server)
  }
}
