#if os(macOS)
  import MyMediaUI
  import SwiftUI

  public struct MacWelcome: View {
    @AppStorage("server") private var address = ""
    @State private var input = "http://127.0.0.1:8787"
    @State private var connection = WelcomeConnection()
    public init() {}

    static func endpoint(_ text: String) throws -> String {
      try WelcomeConnection.endpoint(text)
    }

    public var body: some View {
      let message = connection.message
      let busy = connection.busy
      ZStack {
        Cinema.background
        RadialGradient(
          colors: [Cinema.accent.opacity(0.14), .clear], center: .topTrailing, startRadius: 0,
          endRadius: 530)
        ScrollView {
          VStack(alignment: .leading, spacing: 20) {
            MediaBrand().padding(.bottom, 12)
            Text("连接你的媒体库").font(.largeTitle.bold())
            Text("本机服务可直接使用下方地址。也可输入域名或 IP，例如 https://media.example.com。省略协议时使用 HTTP。")
              .foregroundStyle(.secondary).lineSpacing(4).fixedSize(
                horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 8) {
              Text("服务器地址").mediaSectionTitle()
              TextField("服务器地址", text: $input).textFieldStyle(.plain).padding(13)
                .mediaFieldSurface(radius: 10)
                .onSubmit { connect() }.disabled(busy)
                .onChange(of: input) {
                  connection.reset()
                }
            }
            if !message.isEmpty { Text(message).foregroundStyle(Color.orange) }
            if let setup = connection.setup { Link("打开管理页完成配置", destination: setup) }
            Button(action: connect) {
              HStack {
                if busy { MediaLoading().controlSize(.small) }
                Text(busy ? "正在连接" : "连接媒体库").font(.headline)
                if !busy { Image(systemName: "arrow.right") }
              }.frame(maxWidth: .infinity, minHeight: 44)
            }.buttonStyle(MediaButtonStyle(.primary)).keyboardShortcut(.defaultAction).disabled(
              busy || input.isEmpty)
          }.frame(maxWidth: 390).padding(28).frame(maxWidth: .infinity)
        }.defaultScrollAnchor(.center, for: .alignment).scrollBounceBehavior(.basedOnSize)
      }.frame(minWidth: 450, minHeight: 360).tint(Cinema.accent)
        .environment(\.colorScheme, .dark).preferredColorScheme(.dark)
    }

    private func connect() {
      Task {
        if let target = await connection.check(input) { address = target }
      }
    }
  }
#endif
