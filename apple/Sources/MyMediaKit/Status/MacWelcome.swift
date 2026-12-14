#if os(macOS)
  import SwiftUI

  public struct MacWelcome: View {
    @AppStorage("server") private var address = ""
    @State private var input = "http://127.0.0.1:8787"
    @State private var connection = WelcomeConnection()
    public init() {}

    static func endpoint(_ text: String) throws -> String {
      var value = text.trimmingCharacters(in: .whitespacesAndNewlines)
      _ = try StatusClient.client(value)
      while value.hasSuffix("/") { value.removeLast() }
      return value
    }

    public var body: some View {
      let message = connection.message
      let busy = connection.busy
      ZStack {
        Cinema.background
        RadialGradient(
          colors: [Cinema.accent.opacity(0.14), .clear], center: .topTrailing, startRadius: 0,
          endRadius: 530)
        VStack(alignment: .leading, spacing: 20) {
          MediaBrand().padding(.bottom, 12)
          Text("连接你的媒体库").font(.largeTitle.bold())
          Text("在这台 Mac 上运行服务端时，可以直接使用下方地址。也可以填写局域网内的 MyMedia 服务地址。")
            .foregroundStyle(.secondary).lineSpacing(4).fixedSize(horizontal: false, vertical: true)
          VStack(alignment: .leading, spacing: 8) {
            Text("服务器地址").font(.headline)
            TextField("服务器地址", text: $input).textFieldStyle(.plain).padding(13)
              .background(.white.opacity(0.08), in: .rect(cornerRadius: 10))
              .onSubmit { connect() }.disabled(busy)
              .onChange(of: input) {
                connection.reset()
              }
          }
          if !message.isEmpty { Text(message).foregroundStyle(Color.orange) }
          if let setup = connection.setup { Link("打开管理页完成配置", destination: setup) }
          Button(action: connect) {
            HStack {
              if busy { ProgressView().controlSize(.small) }
              Text(busy ? "正在连接" : "连接媒体库").font(.headline)
              if !busy { Image(systemName: "arrow.right") }
            }.frame(maxWidth: .infinity, minHeight: 44).foregroundStyle(.black).background(
              .white, in: Capsule())
          }.buttonStyle(.plain).keyboardShortcut(.defaultAction).disabled(busy || input.isEmpty)
        }.frame(width: 390).padding(36)
      }.frame(minWidth: 640, minHeight: 520).preferredColorScheme(.dark)
    }

    private func connect() {
      Task {
        if let target = await connection.check(input) { address = target }
      }
    }
  }

  @Observable @MainActor final class WelcomeConnection {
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
        let target = try MacWelcome.endpoint(input)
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
#endif
