import MyMediaKit
import SwiftUI

@main struct MyMediaApp: App {
  @AppStorage("server") private var server = ""
  var body: some Scene {
    WindowGroup {
      if server.isEmpty {
        ConnectionView()
      } else {
        TabView {
          Tab("媒体库", systemImage: "film.stack") { MediaHome(address: server).id(server) }
          Tab("连接与扫描", systemImage: "server.rack") { ConnectionView() }
        }
      }
    }
  }
}
