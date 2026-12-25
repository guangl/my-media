import MyMediaTransport
import SwiftUI

@Observable @MainActor final class WelcomeConnection {
  static func endpoint(_ text: String) throws -> String {
    let input = text.trimmingCharacters(in: .whitespacesAndNewlines)
    let address = input.contains("://") ? input : "http://" + input
    return try ConnectTransport.endpoint(address)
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
      let result: ServiceStatus
      do {
        result = try await fetch(target)
      } catch let error as URLError
        where [.cannotFindHost, .dnsLookupFailed, .networkConnectionLost, .timedOut].contains(
          error.code)
      {
        try await Task.sleep(for: .milliseconds(500))
        result = try await fetch(target)
      }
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
    } catch let error as URLError {
      message = Self.explanation(error)
    } catch {
      message = "无法连接。请确认服务端已启动，再检查地址和端口。"
    }
    return nil
  }

  private static func explanation(_ error: URLError) -> String {
    switch error.code {
    case .badURL:
      return "请输入有效的域名或 IP 地址，仅支持 HTTP 和 HTTPS。"
    case .cannotFindHost, .dnsLookupFailed:
      return "无法解析服务器域名。请检查当前 Wi-Fi 的 DNS 和域名拼写。"
    case .serverCertificateUntrusted, .serverCertificateHasBadDate,
      .serverCertificateHasUnknownRoot, .secureConnectionFailed:
      return "HTTPS 验证失败。请检查服务器证书、有效期和域名。"
    case .notConnectedToInternet, .cannotConnectToHost, .timedOut:
      return "无法连接服务器。请检查当前网络、局域网权限和服务端口。"
    default:
      return error.localizedDescription
    }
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
              Text("输入域名或 IP 地址。省略协议时使用 HTTP，建议填写完整的 HTTPS 地址。")
                .foregroundStyle(.secondary).lineSpacing(3).fixedSize(
                  horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: 12) {
              Text("服务器地址").font(.subheadline.weight(.medium))
              HStack(spacing: 12) {
                Image(systemName: "server.rack").foregroundStyle(.secondary).accessibilityHidden(
                  true)
                TextField("https://media.example.com", text: $input)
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
            "填写服务器根地址，例如 https://media.example.com 或 http://192.168.1.10:8787。"
              + "使用局域网地址时，请连接同一网络。localhost 和 127.0.0.1 指向 iPhone 本机。"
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
        if let endpoint = await connection.check(input) {
          address = endpoint
        }
      }
    }
  }

  private struct WelcomeLandscape: View {
    var body: some View {
      Canvas { context, size in
        let width = size.width
        let height = size.height
        guard width > 0, height > 0 else { return }
        let sky = Path(CGRect(origin: .zero, size: size))
        let horizon = CGPoint(x: width * 0.64, y: height * 0.58)
        context.fill(
          sky,
          with: .radialGradient(
            Gradient(colors: [
              Color(red: 1, green: 0.79, blue: 0.55), Color(red: 0.34, green: 0.65, blue: 0.68),
              Color(red: 0.08, green: 0.27, blue: 0.35), Cinema.background,
            ]), center: horizon, startRadius: 0, endRadius: height * 0.66))
        for index in 1...94 {
          let horizontal = width * CGFloat(index * 103 % 191) / 191
          let vertical = height * CGFloat(index * index * 19 % 233) / 510
          let diameter = CGFloat(1 + index % 3) * 0.45
          context.fill(
            Path(ellipseIn: CGRect(x: horizontal, y: vertical, width: diameter, height: diameter)),
            with: .color(.white.opacity(0.55)))
        }
        let radius = min(width, height) * 0.105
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
          path.move(to: CGPoint(x: 0, y: height))
          for index in 0...400 {
            let segment = min(9, index / 40)
            let fraction = CGFloat(index - segment * 40) / 40
            let noise = sin(CGFloat(index + layer * 31) * 0.32) * 2 + sin(CGFloat(index) * 2.7)
            let vertical =
              height * (heights[segment] * (1 - fraction) + heights[segment + 1] * fraction) + noise
            let horizontal = width * CGFloat(index) / 400
            path.addLine(to: CGPoint(x: horizontal, y: vertical))
            if layer == 3 && index % 3 == 0 {
              let tree = (8 + abs(sin(CGFloat(index) * 2)) * 56) * abs(horizontal / width - 0.5) * 2
              path.addLine(to: CGPoint(x: horizontal + 2, y: vertical - tree))
              path.addLine(to: CGPoint(x: horizontal + 5, y: vertical))
            }
          }
          path.addLine(to: CGPoint(x: width, y: height))
          context.fill(path, with: .color(colors[layer]))
        }
        context.fill(
          sky,
          with: .linearGradient(
            Gradient(colors: [.clear, Cinema.background]),
            startPoint: CGPoint(x: 0, y: height * 0.65), endPoint: CGPoint(x: 0, y: height * 0.94)))
      }.accessibilityHidden(true).allowsHitTesting(false)
    }
  }
#endif
