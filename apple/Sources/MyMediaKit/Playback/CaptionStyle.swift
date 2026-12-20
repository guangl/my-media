import Foundation
import MyMediaUI
import Observation
import SwiftUI
import UniformTypeIdentifiers

enum CaptionScript: String, CaseIterable {
  case original = "原文"
  case device = "跟随系统"
  case simplified = "简体"
  case traditional = "繁体"

  func convert(_ text: String, locale: Locale = .current) -> String {
    let target: Self
    if self == .device {
      switch locale.language.script?.identifier {
      case "Hans": target = .simplified
      case "Hant": target = .traditional
      default: return text
      }
    } else {
      target = self
    }
    guard target != .original else { return text }
    let transform = StringTransform(target == .traditional ? "Hans-Hant" : "Hant-Hans")
    return text.applyingTransform(transform, reverse: false) ?? text
  }
}

enum CaptionAppearance {
  #if os(macOS)
    static let size = 24.0
  #else
    static let size = 20.0
  #endif
  static let sizeRange = 12...60
  static let shadow = false
  static let backgroundOpacity = 0.0

  static func outlineWidth(for size: Double) -> Double {
    max(1, size * 0.06)
  }
}

struct PlayingCaption: PreferenceKey {
  static let defaultValue = ""
  static func reduce(value: inout String, nextValue: () -> String) {
    let next = nextValue()
    if !next.isEmpty { value = next }
  }
}

struct CaptionLabel: View {
  let text: String
  var preview = false
  @AppStorage("captionScript") private var script = CaptionScript.original
  @AppStorage("captionSize") private var size = CaptionAppearance.size
  @AppStorage("captionInset") private var inset = 12.0
  @AppStorage("captionColor") private var color = "白色"
  @AppStorage("captionFont") private var font = "默认"
  @AppStorage("captionStroke") private var stroke = true
  @AppStorage("captionShadow") private var shadow = CaptionAppearance.shadow
  @AppStorage("captionOpacity") private var opacity = CaptionAppearance.backgroundOpacity

  var body: some View {
    let label = Text(verbatim: script.convert(text))
    ZStack {
      if stroke {
        let width = CaptionAppearance.outlineWidth(for: size)
        ForEach(0..<12, id: \.self) { step in
          let angle = Double(step) * .pi / 6
          label.foregroundStyle(.black).offset(x: width * cos(angle), y: width * sin(angle))
            .accessibilityHidden(true)
        }
      }
      label.foregroundStyle(color == "黄色" ? Color.yellow : color == "青色" ? .cyan : .white)
    }
    .font(
      .system(
        size: size,
        design: font == "衬线" ? .serif : font == "圆体" ? .rounded : .default)
    )
    .preference(key: PlayingCaption.self, value: preview ? "" : script.convert(text))
    .tracking(size * 0.04)
    .multilineTextAlignment(.center)
    .compositingGroup()
    .shadow(color: .black.opacity(shadow ? 0.9 : 0), radius: shadow ? 2 : 0, y: shadow ? 2 : 0)
    .padding(4).background(.black.opacity(opacity)).padding(.bottom, preview ? 0 : inset)
    .allowsHitTesting(false)
  }
}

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
      Picker("简繁转换", selection: $script) {
        ForEach(CaptionScript.allCases, id: \.self) { option in Text(option.rawValue).tag(option)
        }
      }
      Picker("字体", selection: $font) {
        ForEach(["默认", "衬线", "圆体"], id: \.self) { Text($0) }
      }
      Picker("颜色", selection: $color) {
        ForEach(["白色", "黄色", "青色"], id: \.self) { Text($0) }
      }
      CaptionSizeSetting(size: $size)
      SettingAmount(
        "距底部", Binding(get: { Int(inset) }, set: { inset = Double($0) }), 0...180, "pt",
        [0, 12, 24, 36, 48, 72])
      Toggle("描边", isOn: $stroke)
      Toggle("阴影", isOn: $shadow)
      LabeledContent("背景不透明度") { Slider(value: $opacity, in: 0...1) }
    }
    Section("字幕速度") {
      CaptionRateField(rate: $rate)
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
        }.padding(.horizontal, 10).frame(minHeight: 32)
          .background(.primary.opacity(0.055), in: .rect(cornerRadius: 9))
          .overlay(
            RoundedRectangle(cornerRadius: 9).strokeBorder(.tint.opacity(focused ? 0.8 : 0))
              .allowsHitTesting(false))
        Button {
          focused = false
          rate = 1
          draft = formatted
        } label: {
          Label("还原", systemImage: "arrow.counterclockwise")
        }.buttonStyle(.borderless).disabled(rate == 1 && draft == formatted)
      }
    }
  }
}

struct CaptionControls: View {
  @Bindable var model: PlayerModel
  @State private var importing = false
  @State var importer = CaptionImport()
  @ViewBuilder private var importControls: some View {
    Button("从文件加载字幕") { importing = true }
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
      if !importer.failure.isEmpty { Text(importer.failure).foregroundStyle(.red) }
      if model.importedCaptions != nil {
        Button("移除手动字幕") { model.importedCaptions = nil }
      }
    } header: {
      Text("字幕")
    } footer: {
      Text("可加载 SRT、VTT、ASS 和 SSA 文件，也可从 ZIP 里选择。外挂字幕以文本显示，图像和播放器内嵌渲染的字幕保留原样。")
    }
  }
}

extension SubtitleWindow {
  static func read(_ url: URL) async throws -> Data {
    guard url.isFileURL else { throw URLError(.unsupportedURL) }
    let accessed = url.startAccessingSecurityScopedResource()
    defer { if accessed { url.stopAccessingSecurityScopedResource() } }
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    guard let data = try file.read(upToCount: (8 << 20) + 1), data.count <= 8 << 20 else {
      throw URLError(.cannotDecodeContentData)
    }
    return data
  }

  static func imported(from url: URL) async throws -> SubtitleWindow {
    guard url.isFileURL, ["srt", "vtt", "ass", "ssa"].contains(url.pathExtension.lowercased())
    else {
      throw URLError(.unsupportedURL)
    }
    let data = try await read(url)
    let parsed = try OfflinePlayback.decode(data, name: url.lastPathComponent)
    guard !parsed.cues.isEmpty else { throw URLError(.cannotDecodeContentData) }
    return parsed
  }
}

extension SessionInfo {
  func plainSubtitle(_ value: String) -> Bool {
    guard let index = Int(value), index > 0 else { return false }
    let rows = tracks.filter { $0.hasPrefix("subtitle") }
    guard index <= rows.count else { return false }
    let fields = rows[index - 1].split(separator: " ")
    return fields.count >= 3 && ["subrip", "webvtt", "text", "mov_text"].contains(fields[2])
  }
}

extension PlayerModel {
  func useCaptionOverlay(_ selection: String) -> Bool {
    #if os(iOS)
      return offline == nil && info?.plainSubtitle(selection) == true
    #else
      return false
    #endif
  }
}

extension PlayerScreen {
  @ViewBuilder var captions: some View {
    if let imported = player.importedCaptions {
      VStack {
        Spacer()
        let text = imported.text(at: player.subtitleTime)
        if !text.isEmpty { CaptionLabel(text: text) }
      }
    } else if let local = player.offline, let index = local.externalIndex(player.subtitle) {
      OnlineCaptions(
        info: local.session, client: client, index: index, time: player.subtitleTime,
        player: player, local: local
      )
      .id(local.session.session + player.subtitle + "-\(player.captionGeneration)")
    } else if player.offline == nil, let info = player.info,
      let index = info.onlineIndex(player.subtitle)
    {
      OnlineCaptions(
        info: info, client: client, index: index, time: player.subtitleTime, player: player
      )
      .id(info.session + player.subtitle + "-\(player.captionGeneration)")
    } else if player.engine == "apple" || player.useCaptionOverlay(player.subtitle),
      let info = player.info,
      let track = Int(player.subtitle), track > 0, let url = try? client.mediaURL(info)
    {
      SubtitleOverlay(
        url: url, track: track - 1, time: player.subtitleTime, native: player.native,
        delay: player.subtitleDelay, rate: player.captionRate
      )
      .id(info.session + player.subtitle + "-\(player.captionGeneration)")
      #if os(iOS)
        .padding(
          .bottom,
          info.plainSubtitle(player.subtitle) && !locked
            && (visible || player.paused || dragging || keepControls) ? 112 : 0)
      #endif
    }
  }
}

@MainActor @Observable
final class CaptionImport {
  private(set) var archive: CaptionArchive?
  private(set) var failure = ""
  private var generation = 0

  func open(_ url: URL, in model: PlayerModel) async {
    generation += 1
    let token = generation
    archive = nil
    failure = ""
    do {
      if url.pathExtension.lowercased() == "zip" {
        let result = try await CaptionArchive(data: SubtitleWindow.read(url))
        if token == generation { archive = result }
      } else {
        let window = try await SubtitleWindow.imported(from: url)
        if token == generation { install(window, in: model) }
      }
    } catch {
      if token == generation { failure = "无法加载，请选择 8 MiB 以内的 UTF-8 字幕文件。" }
    }
  }

  func select(_ entry: CaptionArchive.Entry, in model: PlayerModel) async {
    guard let archive else { return }
    generation += 1
    let token = generation
    do {
      let window = try await archive.load(entry)
      if token == generation { install(window, in: model) }
    } catch {
      if token == generation { failure = "无法读取该字幕，请检查文件编码和压缩方式。" }
    }
  }

  private func install(_ window: SubtitleWindow, in model: PlayerModel) {
    model.track("sid", value: "no")
    model.importedCaptions = window
    failure = ""
  }
}
