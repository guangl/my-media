import MyMediaUI
import SwiftUI
import UniformTypeIdentifiers

struct CaptionPreview: View {
  var body: some View {
    CaptionLabel(text: "字幕預覽", preview: true)
      .frame(maxWidth: .infinity, minHeight: 90)
      .background(
        LinearGradient(
          colors: [.indigo.opacity(0.8), .black], startPoint: .topLeading, endPoint: .bottomTrailing
        ), in: .rect(cornerRadius: 10))
  }
}

struct CaptionSizeSetting: View {
  @Binding var size: Double
  var body: some View {
    SettingAmount(
      "字幕字号", Binding(get: { Int(size) }, set: { size = Double($0) }),
      CaptionAppearance.sizeRange, "pt", [12, 16, 20, 24, 28, 32, 40, 48, 60])
  }
}

struct CaptionSettings: View {
  @AppStorage("captionScript") private var script = CaptionScript.original
  @AppStorage("captionSize") private var size = CaptionAppearance.size
  @AppStorage("captionInset") private var inset = 12.0
  @AppStorage("captionColor") private var color = "白色"
  @AppStorage("captionFont") private var font = "默认"
  @AppStorage("captionStroke") private var stroke = true
  @AppStorage("captionShadow") private var shadow = CaptionAppearance.shadow
  @AppStorage("captionOpacity") private var opacity = CaptionAppearance.backgroundOpacity

  @AppStorage("captionRate") private var rate = 1.0
  var body: some View {
    Section("字幕外观") {
      CaptionPreview()
      choices("简繁转换", $script, CaptionScript.allCases.map { ($0, $0.rawValue) })
      choices("字体", $font, ["默认", "衬线", "圆体"].map { ($0, $0) })
      choices("颜色", $color, ["白色", "黄色", "青色"].map { ($0, $0) })
      CaptionSizeSetting(size: $size)
      SettingAmount(
        "距底部", Binding(get: { Int(inset) }, set: { inset = Double($0) }), 0...180, "pt",
        [0, 12, 24, 36, 48, 72])
      Toggle("描边", isOn: $stroke).toggleStyle(MediaSwitchStyle())
      Toggle("阴影", isOn: $shadow).toggleStyle(MediaSwitchStyle())
      MediaSlider("背景不透明度", value: $opacity, unit: "%", displayScale: 100)
    }
    Section("字幕速度") {
      CaptionRateField(rate: $rate)
    }
  }

  private func choices<Value: Hashable>(
    _ title: String, _ selection: Binding<Value>, _ options: [(Value, String)]
  ) -> some View {
    MediaSettingRow(title) {
      MediaChoiceGroup(title, selection: selection, options: options)
    }
  }

  static var savedRate: Double {
    validRate(UserDefaults.standard.object(forKey: "captionRate") as? Double ?? 1)
  }

  static func validRate(_ value: Double) -> Double {
    value.isFinite ? min(2, max(0.5, value)) : 1
  }
}

struct CaptionRateField: View {
  @Binding var rate: Double
  @State private var draft = ""
  @FocusState private var focused: Bool

  static func parse(_ text: String) -> Double? {
    let normalized = text.trimmingCharacters(in: .whitespacesAndNewlines)
      .replacingOccurrences(of: ",", with: ".")
    guard let value = Double(normalized), value.isFinite else { return nil }
    return (CaptionSettings.validRate(value) * 1000).rounded() / 1000
  }

  private var formatted: String {
    rate.formatted(.number.precision(.fractionLength(3)))
  }

  private func commit() {
    if draft != formatted, let value = Self.parse(draft) { rate = value }
    draft = formatted
  }

  var body: some View {
    MediaSettingRow("倍率") {
      HStack(spacing: 12) {
        HStack(spacing: 5) {
          TextField("倍率", text: $draft)
            .labelsHidden().textFieldStyle(.plain).multilineTextAlignment(.trailing)
            .monospacedDigit().frame(width: 56).focused($focused)
            .onSubmit {
              commit()
              focused = false
            }
            .onChange(of: focused) { _, active in if !active { commit() } }
            .onChange(of: rate, initial: true) { _, _ in draft = formatted }
          Text("×").foregroundStyle(.secondary)
          Menu {
            ForEach([0.5, 0.75, 0.96, 1, 1.042, 1.25, 1.5, 2], id: \.self) { value in
              Button(value.formatted() + "×") {
                focused = false
                rate = value
                draft = formatted
              }
            }
          } label: {
            Image(systemName: "chevron.down").font(.caption.bold())
          }.menuIndicator(.hidden).buttonStyle(.plain).accessibilityLabel("常用倍率")
        }.padding(.horizontal, 10).frame(minHeight: MediaMetrics.height)
          .mediaFieldSurface(focused: focused)
        Button {
          focused = false
          rate = 1
          draft = formatted
        } label: {
          Label("还原", systemImage: "arrow.counterclockwise")
        }.buttonStyle(MediaButtonStyle(.inline)).disabled(rate == 1 && draft == formatted)
      }
    }
  }
}

struct CaptionControls: View {
  @Bindable var model: PlayerModel
  @State private var importing = false
  @State var importer = CaptionImport()
  @ViewBuilder private var importControls: some View {
    Button("从文件加载字幕") { importing = true }.buttonStyle(MediaButtonStyle(.inline))
      .fileImporter(isPresented: $importing, allowedContentTypes: [.data]) { result in
        guard case .success(let url) = result else { return }
        Task { await importer.open(url, in: model) }
      }
    if let archive = importer.archive {
      Menu("从 ZIP 选择字幕") {
        ForEach(archive.entries) { entry in
          Button(entry.name) { Task { await importer.select(entry, in: model) } }
        }
      }
    }
  }

  var body: some View {
    Section {
      importControls
      if !importer.failure.isEmpty { MediaNotice(importer.failure, .error) }
      if model.importedCaptions != nil {
        Button("移除手动字幕", role: .destructive) { model.importedCaptions = nil }.buttonStyle(
          MediaButtonStyle(.inline))
      }
    } header: {
      Text("字幕")
    } footer: {
      Text("可加载 SRT、VTT、ASS 和 SSA 文件，也可从 ZIP 里选择。外挂字幕以文本显示，图像和播放器内嵌渲染的字幕保留原样。")
    }
  }
}
