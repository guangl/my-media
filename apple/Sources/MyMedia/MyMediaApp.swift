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
struct ConnectionView: View {
  @AppStorage("server") private var address = ""
  @State private var input = ""
  @State private var message = "输入局域网服务地址"
  @State private var rows: [ScanTask] = []
  @State private var request = UUID()
  private let labels = [
    "running": "扫描中", "completed": "已完成", "queued": "等待中", "paused": "已暂停", "failed": "失败",
    "cancelled": "已取消",
  ]
  var body: some View {
    Form {
      Section("MyMedia") {
        TextField("服务器地址", text: $input)
          .textContentType(.URL)
          .onSubmit { connect() }
        Button("检测连接") { connect() }.disabled(input.isEmpty)
        Text(message).foregroundStyle(.secondary)
      }
      if !rows.isEmpty {
        Section("最近扫描") {
          ForEach(rows) { row in
            LabeledContent(
              row.library, value: "\(labels[row.status] ?? row.status) · \(row.files) 个视频")
            if row.status == "running" {
              ProgressView(value: Double(row.completedRoots), total: Double(max(1, row.totalRoots)))
              Text("目录 \(row.completedRoots)/\(row.totalRoots) · \(Int(row.speed)) 个视频/秒")
              if row.etaSeconds > 0 { Text("预计剩余 \(row.etaSeconds) 秒") }
            }
            if !row.reason.isEmpty { Text(row.reason).foregroundStyle(.secondary) }
          }
        }
      }
    }.formStyle(.grouped).padding()
      .onAppear { input = address }
      .task(id: request) {
        let endpoint = address
        guard !endpoint.isEmpty else { return }
        rows = []
        while !Task.isCancelled {
          do {
            let status = try await StatusClient.fetch(endpoint)
            try Task.checkCancellation()
            let label =
              [
                "connected": "已连接", "busy": "繁忙", "unavailable": "连接失败", "unconfigured": "待配置",
                "incompatible": "版本不兼容",
              ][status.database] ?? "未知"
            message = "MyMedia v\(status.version) · 数据库\(label)"
            if status.initialized {
              for try await snapshot in try StatusClient.watch(endpoint) {
                try Task.checkCancellation()
                rows = snapshot
              }
            } else if status.database == "unconfigured" || status.database == "connected" {
              message += " · 请在 Web 后台完成配置"
              return
            }
          } catch {
            if Task.isCancelled { return }
            message = "连接中断，正在重试"
            if (error as? URLError)?.code == .badURL {
              message = "请检查地址及协议"
              return
            }
          }
          do { try await Task.sleep(for: .seconds(3)) } catch { return }
        }
      }
  }
  func connect() {
    address = input.trimmingCharacters(in: .whitespacesAndNewlines)
    request = UUID()
    message = "正在连接…"
  }
}
