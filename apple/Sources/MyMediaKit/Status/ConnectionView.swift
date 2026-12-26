import MyMediaUI
import SwiftUI

public struct ConnectionView: View {
  public init() {}
  #if os(macOS)
    private var embedded = false
    init(embedded: Bool) { self.embedded = embedded }
    private var compact = false
    init(compact: Bool, rows: [ScanTask] = []) {
      self.compact = compact
      _rows = State(initialValue: rows)
    }
    @Environment(\.dismiss) private var dismiss
  #endif

  @AppStorage("server") private var address = ""
  @State private var input = ""
  @State private var message = "输入服务器地址"
  @State private var editingAddress = false
  @State private var validation = WelcomeConnection()
  @State private var online = false
  @State private var rows: [ScanTask] = []
  @State private var request = UUID()
  private let labels = [
    "running": "扫描中", "completed": "已完成", "queued": "等待中", "paused": "已暂停", "failed": "失败",
    "cancelled": "已取消",
  ]
  public var body: some View {
    Group {
      #if os(macOS)
        if embedded {
          Section("家庭媒体库") { serverDetails }
          scans
          Section("本机") {
            LabeledContent(
              "客户端版本",
              value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString")
                as? String ?? "开发版")
            if let free = DownloadStore.shared?.available {
              LabeledContent(
                "可用空间", value: ByteCountFormatter.string(fromByteCount: free, countStyle: .file))
            }
          }
        } else if compact {
          VStack(alignment: .leading, spacing: 18) {
            HStack {
              MediaHeading("连接与扫描")
              Spacer()
              Button("完成") { dismiss() }.buttonStyle(MediaButtonStyle(.primary)).keyboardShortcut(
                .cancelAction)
            }
            serverDetails
            if !rows.isEmpty {
              ScrollView { VStack(alignment: .leading, spacing: 10) { scans } }
                .frame(height: min(240, CGFloat(rows.count) * 72))
            }
          }.padding(24).frame(minWidth: 360, idealWidth: 480, maxWidth: .infinity)
        } else {
          settings
        }
      #else
        settings
      #endif
    }
    .onAppear { input = address }
    .task(id: request) { await monitor() }
  }

  #if os(macOS)
    private func verifyAddress() {
      Task {
        if let target = await validation.check(input),
          !Task.isCancelled
        {
          address = target
          editingAddress = false
          request = UUID()
        }
      }
    }
    private var serverDetails: some View {
      VStack(alignment: .leading, spacing: 14) {
        HStack(spacing: 12) {
          Image(systemName: "server.rack").font(.title2).foregroundStyle(.tint)
            .frame(width: 42, height: 42).background(
              .tint.opacity(0.12), in: .rect(cornerRadius: 12))
          VStack(alignment: .leading, spacing: 4) {
            Text(URL(string: address)?.host() ?? "家庭媒体库").font(.headline)
            HStack(spacing: 6) {
              Circle().fill(online ? Color.green : Color.secondary).frame(width: 7, height: 7)
              Text(message).font(.subheadline).foregroundStyle(.secondary)
            }
          }
          Spacer()
          Button("重新检测", systemImage: "arrow.clockwise") { request = UUID() }
            .buttonStyle(MediaButtonStyle(.inline)).disabled(validation.busy)
        }
        Divider()
        if editingAddress || address.isEmpty {
          Text("服务器地址").font(.subheadline).foregroundStyle(.secondary)
          TextField("https://media.example.com", text: $input)
            .labelsHidden().textFieldStyle(.plain).padding(10)
            .mediaFieldSurface(radius: 8)
            .disabled(validation.busy).onSubmit { verifyAddress() }
          Text("可填写域名或 IP 和端口，省略协议时使用 HTTP。").font(.caption).foregroundStyle(.secondary)
          if !validation.message.isEmpty { Text(validation.message).foregroundStyle(.secondary) }
          HStack {
            Spacer()
            if !address.isEmpty {
              Button("取消") {
                input = address
                editingAddress = false
                validation.reset()
              }
              .disabled(validation.busy)
            }
            Button(validation.busy ? "正在连接…" : "连接") { verifyAddress() }
              .buttonStyle(MediaButtonStyle(.primary)).disabled(validation.busy || input.isEmpty)
          }
        } else {
          HStack {
            VStack(alignment: .leading, spacing: 5) {
              Text("服务器地址").font(.subheadline).foregroundStyle(.secondary)
              Text(address).textSelection(.enabled).lineLimit(2)
            }
            Spacer()
            Button("更改", systemImage: "pencil") {
              input = address
              editingAddress = true
            }
            .buttonStyle(MediaButtonStyle(.inline))
          }
        }
      }
    }
  #endif

  private var settings: some View {
    Form {
      #if os(iOS)
        Section {
          VStack(spacing: 10) {
            Image(systemName: "server.rack").font(.system(size: 34, weight: .medium))
              .foregroundStyle(.tint).padding(16).background(.tint.opacity(0.1), in: Circle())
            MediaHeading(URL(string: address)?.host() ?? "未连接")
            HStack(spacing: 6) {
              Circle().fill(online ? Color.green : Color.secondary).frame(width: 8, height: 8)
              Text(message).font(.subheadline).foregroundStyle(.secondary)
            }
          }.frame(maxWidth: .infinity).padding(.vertical, 12)
        }.listRowBackground(Color.clear)
        Section("服务器") {
          Button {
            input = address
            validation.reset()
            editingAddress = true
          } label: {
            HStack {
              Text("地址").foregroundStyle(.primary)
              Spacer()
              Text(address.isEmpty ? "添加服务器" : address).foregroundStyle(.secondary).lineLimit(1)
              Image(systemName: "chevron.right").font(.caption.bold()).foregroundStyle(.tertiary)
            }.contentShape(Rectangle())
          }.buttonStyle(MediaCardButtonStyle())
          if !address.isEmpty {
            Button("重新检测", systemImage: "arrow.clockwise") { request = UUID() }.buttonStyle(
              MediaButtonStyle(.inline))
          }
        }
      #else
        Section { serverDetails }
      #endif
      scans
    }.formStyle(.grouped)
      #if os(iOS)
        .sheet(isPresented: $editingAddress) {
          NavigationStack {
            Form {
              Section("服务器地址") {
                TextField("https://media.example.com", text: $input)
                .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                .disabled(validation.busy)
                Text("可填写域名或 IP 和端口，省略协议时使用 HTTP。").font(.caption).foregroundStyle(.secondary)
              }
              if !validation.message.isEmpty {
                Text(validation.message).foregroundStyle(.secondary)
              }
              Button(validation.busy ? "正在连接…" : "连接并保存") {
                Task {
                  if let target = await validation.check(input),
                    editingAddress
                  {
                    address = target
                    request = UUID()
                    editingAddress = false
                  }
                }
              }.buttonStyle(MediaButtonStyle(.primary)).disabled(validation.busy || input.isEmpty)
            }.navigationTitle("更改服务器").navigationBarTitleDisplayMode(.inline)
            .toolbar {
              ToolbarItem(placement: .cancellationAction) {
                Button("取消") { editingAddress = false }.disabled(validation.busy)
              }
            }
          }.presentationDetents([.medium, .large]).interactiveDismissDisabled(validation.busy)
        }
      #endif
  }

  @ViewBuilder private var scans: some View {
    if !rows.isEmpty {
      Section("最近扫描") {
        ForEach(rows) { row in
          LabeledContent(
            row.library, value: "\(labels[row.status] ?? row.status) · \(row.files) 个文件")
          if row.status == "running" {
            MediaProgress(
              Double(row.completedRoots) / Double(max(1, row.totalRoots)), label: "扫描进度")
            Text("目录 \(row.completedRoots)/\(row.totalRoots) · \(Int(row.speed)) 个文件/秒")
            if row.etaSeconds > 0 { Text("预计剩余 \(row.etaSeconds) 秒") }
          }
          if !row.reason.isEmpty { Text(row.reason).foregroundStyle(.secondary) }
        }
      }
    }
  }

}

extension ConnectionView {
  private func monitor() async {
    let endpoint = address
    guard !endpoint.isEmpty else { return }
    rows = []
    online = false
    message = "正在检测…"
    while !Task.isCancelled {
      do {
        let status = try await StatusClient.fetch(endpoint)
        try Task.checkCancellation()
        let label =
          [
            "connected": "已连接", "busy": "繁忙", "unavailable": "连接失败", "unconfigured": "待配置",
            "incompatible": "版本不兼容",
          ][status.database] ?? "未知"
        online = status.initialized && status.database == "connected"
        message = "\(MediaIdentity.name) v\(status.version) · 数据库\(label)"
        #if os(iOS)
          if online { message = "已连接 · \(MediaIdentity.name) v\(status.version)" }
        #endif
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
        online = false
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
