import MyMediaKit
import SwiftUI

@main struct MyMediaApp: App {
  var body: some Scene {
    WindowGroup { ConnectionView() }
  }
}

struct ConnectionView: View {
  @AppStorage("server") private var address = "http://127.0.0.1:8787"
  @State private var message = "输入局域网服务地址"
  @State private var checking = false
  var body: some View {
    Form {
      Section("MyMedia") {
        TextField("服务器地址", text: $address).disabled(checking)
          .onChange(of: address) { message = "等待检测" }
        Button("检测连接") {
          checking = true
          message = "正在连接…"
          Task {
            defer { checking = false }
            do {
              let status = try await StatusClient.fetch(address)
              let label =
                ["connected": "已连接", "busy": "繁忙", "unavailable": "连接失败", "unconfigured": "待配置"][
                  status.database] ?? "未知"
              message = "MyMedia v\(status.version) · 数据库\(label)"
            } catch { message = error.localizedDescription }
          }
        }.disabled(checking)
        Text(message).foregroundStyle(.secondary)
      }
    }.formStyle(.grouped).padding()
  }
}
