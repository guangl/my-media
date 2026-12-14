import MyMediaKit
import SwiftUI

@main struct MyMediaApp: App {
  @AppStorage("server") private var server = ""
  var body: some Scene {
    WindowGroup {
      if server.isEmpty {
        ConnectionView()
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
    TabView {
      Tab("首页", systemImage: "house") { ShelfHome(address: server).id(server) }
      Tab("媒体库", systemImage: "film.stack") { MediaHome(address: server).id(server) }
      Tab("连接与扫描", systemImage: "server.rack") { ConnectionView() }
    }
  }
}
