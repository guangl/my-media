import SwiftUI

public struct ConnectionView: View {
  public init() {}
  #if os(macOS)
    private var embedded = false
    init(embedded: Bool) { self.embedded = embedded }
    private var compact = false
    init(compact: Bool) { self.compact = compact }
    @Environment(\.dismiss) private var dismiss
  #endif

  @AppStorage("server") private var address = ""
  @State private var input = ""
  @State private var message = "输入局域网服务地址"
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
              Text("连接与扫描").font(.title2.bold())
              Spacer()
              Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            serverDetails
            if !rows.isEmpty {
              ScrollView { VStack(alignment: .leading, spacing: 10) { scans } }
                .frame(height: min(240, CGFloat(rows.count) * 72))
            }
          }.padding(24).frame(width: 480)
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
        if let target = await validation.check(WelcomeConnection.phoneAddress(input)),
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
            .buttonStyle(.borderless).disabled(validation.busy)
        }
        Divider()
        if editingAddress || address.isEmpty {
          Text("服务器地址").font(.subheadline).foregroundStyle(.secondary)
          TextField("主机名或 IP 地址和端口", text: $input)
            .labelsHidden().textFieldStyle(.plain).padding(10)
            .background(.primary.opacity(0.06), in: .rect(cornerRadius: 8))
            .disabled(validation.busy).onSubmit { verifyAddress() }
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
              .buttonStyle(.borderedProminent).disabled(validation.busy || input.isEmpty)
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
            .buttonStyle(.borderless)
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
            Text(URL(string: address)?.host() ?? "未连接").font(.title2.bold())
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
          }.buttonStyle(.plain)
          if !address.isEmpty {
            Button("重新检测", systemImage: "arrow.clockwise") { request = UUID() }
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
                TextField("主机名或 IP 地址和端口", text: $input)
                .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                .disabled(validation.busy)
              }
              if !validation.message.isEmpty {
                Text(validation.message).foregroundStyle(.secondary)
              }
              Button(validation.busy ? "正在连接…" : "连接并保存") {
                Task {
                  if let target = await validation.check(WelcomeConnection.phoneAddress(input)),
                    editingAddress
                  {
                    address = target
                    request = UUID()
                    editingAddress = false
                  }
                }
              }.disabled(validation.busy || input.isEmpty)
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
            ProgressView(value: Double(row.completedRoots), total: Double(max(1, row.totalRoots)))
            Text("目录 \(row.completedRoots)/\(row.totalRoots) · \(Int(row.speed)) 个文件/秒")
            if row.etaSeconds > 0 { Text("预计剩余 \(row.etaSeconds) 秒") }
          }
          if !row.reason.isEmpty { Text(row.reason).foregroundStyle(.secondary) }
        }
      }
    }
  }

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
        message = "MyMedia v\(status.version) · 数据库\(label)"
        #if os(iOS)
          if online { message = "已连接 · MyMedia v\(status.version)" }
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
  func connect() {
    address = input.trimmingCharacters(in: .whitespacesAndNewlines)
    request = UUID()
    message = "正在连接…"
  }
}

@Observable @MainActor final class WelcomeConnection {
  static func phoneAddress(_ input: String) -> String {
    let value = input.trimmingCharacters(in: .whitespacesAndNewlines)
    return value.isEmpty || value.contains("://") ? value : "http://" + value
  }

  static func endpoint(_ text: String) throws -> String {
    var value = text.trimmingCharacters(in: .whitespacesAndNewlines)
    _ = try StatusClient.client(value)
    while value.hasSuffix("/") { value.removeLast() }
    return value
  }

  private(set) var busy = false
  private(set) var setup: URL?
  private(set) var message = ""
  func reset() {
    setup = nil
    message = ""
  }
  func check(
    _ input: String,
    fetch: (String) async throws -> ServiceStatus = { try await StatusClient.fetch($0) }
  ) async -> String? {
    guard !busy else { return nil }
    reset()
    busy = true
    defer { busy = false }
    do {
      let target = try Self.endpoint(input)
      let result = try await fetch(target)
      guard result.initialized else {
        if ["connected", "unconfigured"].contains(result.database) {
          setup = URL(string: target)?.appending(path: "setup")
          message = "服务器尚未完成初始化。"
        } else {
          message = "数据库暂不可用，请检查服务端。"
        }
        return nil
      }
      return target
    } catch URLError.badURL { message = "请输入完整的 http 或 https 地址。" } catch {
      message = "无法连接。请确认服务端已启动，再检查地址和端口。"
    }
    return nil
  }
}

#if os(iOS)
  public struct PhoneWelcome: View {
    @AppStorage("server") private var address = ""
    @State private var input = ""
    @State private var connection = WelcomeConnection()
    @State private var help = false
    @FocusState private var editing: Bool

    public init() {}

    public var body: some View {
      GeometryReader { proxy in
        let compact = proxy.size.height < 570
        ScrollView {
          VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 9) {
              Image(systemName: "play.square.stack.fill").foregroundStyle(Cinema.accent)
                .font(.title2).accessibilityHidden(true)
              MediaBrand()
            }.padding(.top, 16)
            Spacer(minLength: compact ? 30 : 200)
            VStack(alignment: .leading, spacing: 12) {
              Text("连接你的媒体库").font(.largeTitle.bold())
              Text("请让 iPhone 和媒体服务器连接同一局域网。")
                .foregroundStyle(.secondary).lineSpacing(3).fixedSize(
                  horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: 12) {
              Text("服务器地址").font(.subheadline.weight(.medium))
              HStack(spacing: 12) {
                Image(systemName: "server.rack").foregroundStyle(.secondary).accessibilityHidden(
                  true)
                TextField("192.168.1.10:8787", text: $input)
                  .accessibilityLabel("服务器地址").keyboardType(.URL)
                  .textInputAutocapitalization(.never).autocorrectionDisabled()
                  .focused($editing).submitLabel(.go).onSubmit(connect)
                  .disabled(connection.busy).onChange(of: input) { connection.reset() }
                if !input.isEmpty && !connection.busy {
                  Button("清空地址", systemImage: "xmark.circle.fill") { input = "" }
                    .labelStyle(.iconOnly).foregroundStyle(.secondary).frame(width: 44, height: 44)
                }
              }.padding(.leading, 16).padding(.trailing, 6).frame(minHeight: 56)
                .background(.white.opacity(0.075), in: .rect(cornerRadius: 16))
                .overlay {
                  RoundedRectangle(cornerRadius: 16)
                    .stroke(editing ? Cinema.accent : .white.opacity(0.15), lineWidth: 1)
                    .allowsHitTesting(false)
                }
              if !connection.message.isEmpty {
                Text(connection.message).font(.subheadline).foregroundStyle(.orange)
              }
              if let setup = connection.setup { Link("打开管理页完成配置", destination: setup) }
            }.padding(.top, 30)
            Button(action: connect) {
              HStack {
                if connection.busy { ProgressView().tint(.black) }
                Text(connection.busy ? "正在连接…" : "连接媒体库").font(.headline)
                if !connection.busy { Image(systemName: "arrow.right") }
              }.frame(maxWidth: .infinity, minHeight: 42)
            }.buttonStyle(.borderedProminent).tint(Cinema.accent).foregroundStyle(Cinema.background)
              .disabled(connection.busy).padding(.top, 22)
            Button("在哪里查看服务器地址？") { help = true }
              .font(.subheadline).foregroundStyle(.secondary)
              .frame(maxWidth: .infinity, minHeight: 52).padding(.top, 8)
          }.padding(.horizontal, 28).padding(.bottom, 24)
            .frame(maxWidth: 500, minHeight: proxy.size.height, alignment: .leading)
            .frame(maxWidth: .infinity)
        }.scrollDismissesKeyboard(.interactively)
          .background {
            VStack(spacing: 0) {
              WelcomeLandscape().frame(height: compact ? 0 : proxy.size.height * 0.62)
              Spacer(minLength: 0)
            }.background(Cinema.background).ignoresSafeArea()
          }
      }.tint(Cinema.accent).preferredColorScheme(.dark)
        .alert("查看服务器地址", isPresented: $help) {
          Button("知道了", role: .cancel) {}
        } message: {
          Text(
            "在电脑上打开 MyMedia 管理页，复制地址栏中的局域网 IP 和端口，例如 192.168.1.10:8787。如果显示 localhost 或 127.0.0.1，请换成电脑的局域网 IP。"
          )
        }
    }

    private func connect() {
      guard !input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
        editing = true
        return
      }
      editing = false
      Task {
        if let endpoint = await connection.check(WelcomeConnection.phoneAddress(input)) {
          address = endpoint
        }
      }
    }
  }

  private struct WelcomeLandscape: View {
    var body: some View {
      Canvas { context, size in
        let w = size.width
        let h = size.height
        guard w > 0, h > 0 else { return }
        let sky = Path(CGRect(origin: .zero, size: size))
        let horizon = CGPoint(x: w * 0.64, y: h * 0.58)
        context.fill(
          sky,
          with: .radialGradient(
            Gradient(colors: [
              Color(red: 1, green: 0.79, blue: 0.55), Color(red: 0.34, green: 0.65, blue: 0.68),
              Color(red: 0.08, green: 0.27, blue: 0.35), Cinema.background,
            ]), center: horizon, startRadius: 0, endRadius: h * 0.66))
        for i in 1...94 {
          let x = w * CGFloat(i * 103 % 191) / 191
          let y = h * CGFloat(i * i * 19 % 233) / 510
          let r = CGFloat(1 + i % 3) * 0.45
          context.fill(
            Path(ellipseIn: CGRect(x: x, y: y, width: r, height: r)),
            with: .color(.white.opacity(0.55)))
        }
        let radius = min(w, h) * 0.105
        context.fill(
          Path(
            ellipseIn: CGRect(
              x: horizon.x - radius, y: horizon.y - 1.55 * radius,
              width: 2 * radius, height: 2 * radius)),
          with: .color(Color(red: 1, green: 0.93, blue: 0.76)))
        let ridges: [[CGFloat]] = [
          [0.50, 0.44, 0.50, 0.40, 0.49, 0.57, 0.61, 0.60, 0.53, 0.45, 0.51],
          [0.49, 0.52, 0.47, 0.55, 0.56, 0.63, 0.66, 0.63, 0.59, 0.55, 0.50],
          [0.56, 0.61, 0.62, 0.66, 0.67, 0.71, 0.70, 0.68, 0.64, 0.62, 0.58],
          [0.60, 0.66, 0.71, 0.75, 0.77, 0.79, 0.76, 0.73, 0.71, 0.66, 0.63],
        ]
        let colors = [
          Color(red: 0.31, green: 0.48, blue: 0.54), Color(red: 0.17, green: 0.36, blue: 0.43),
          Color(red: 0.07, green: 0.23, blue: 0.30), Color(red: 0.04, green: 0.13, blue: 0.18),
        ]
        for (layer, heights) in ridges.enumerated() {
          var path = Path()
          path.move(to: CGPoint(x: 0, y: h))
          for i in 0...400 {
            let j = min(9, i / 40)
            let t = CGFloat(i - j * 40) / 40
            let noise = sin(CGFloat(i + layer * 31) * 0.32) * 2 + sin(CGFloat(i) * 2.7)
            let y = h * (heights[j] * (1 - t) + heights[j + 1] * t) + noise
            let x = w * CGFloat(i) / 400
            path.addLine(to: CGPoint(x: x, y: y))
            if layer == 3 && i % 3 == 0 {
              let tree = (8 + abs(sin(CGFloat(i) * 2)) * 56) * abs(x / w - 0.5) * 2
              path.addLine(to: CGPoint(x: x + 2, y: y - tree))
              path.addLine(to: CGPoint(x: x + 5, y: y))
            }
          }
          path.addLine(to: CGPoint(x: w, y: h))
          context.fill(path, with: .color(colors[layer]))
        }
        context.fill(
          sky,
          with: .linearGradient(
            Gradient(colors: [.clear, Cinema.background]),
            startPoint: CGPoint(x: 0, y: h * 0.65), endPoint: CGPoint(x: 0, y: h * 0.94)))
      }.accessibilityHidden(true).allowsHitTesting(false)
    }
  }
#endif
