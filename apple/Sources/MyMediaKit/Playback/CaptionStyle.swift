import Foundation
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
  static let shadow = false
  static let backgroundOpacity = 0.0

  static func outlineWidth(for size: Double) -> Double {
    max(1, size * 0.06)
  }
}

struct CaptionLabel: View {
  let text: String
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
    .tracking(size * 0.04)
    .multilineTextAlignment(.center)
    .compositingGroup()
    .shadow(color: .black.opacity(shadow ? 0.9 : 0), radius: shadow ? 2 : 0, y: shadow ? 2 : 0)
    .padding(4).background(.black.opacity(opacity)).padding(.bottom, inset)
    .allowsHitTesting(false)
  }
}

struct CaptionControls: View {
  @Bindable var model: PlayerModel
  @State private var importing = false
  @AppStorage("captionExpanded") private var expanded = false
  @State var importer = CaptionImport()
  @AppStorage("captionScript") private var script = CaptionScript.original
  @AppStorage("captionSize") private var size = CaptionAppearance.size
  @AppStorage("captionInset") private var inset = 12.0
  @AppStorage("captionColor") private var color = "白色"
  @AppStorage("captionFont") private var font = "默认"
  @AppStorage("captionStroke") private var stroke = true
  @AppStorage("captionShadow") private var shadow = CaptionAppearance.shadow
  @AppStorage("captionOpacity") private var opacity = CaptionAppearance.backgroundOpacity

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
      DisclosureGroup("字幕速度") {
        Stepper(
          "字幕速度 " + String(format: "%.3f×", model.captionRate),
          value: $model.captionRate, in: 0.5...2, step: 0.001)
        Button("恢复原始字幕速度") { model.captionRate = 1 }
      }
      DisclosureGroup("文本字幕外观", isExpanded: $expanded) {
        CaptionLabel(text: "精彩画面 · 字幕預覽").frame(maxWidth: .infinity).background(.gray)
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
        Stepper("字号 \(Int(size))", value: $size, in: 12...60)
        Stepper("距底部 \(Int(inset))", value: $inset, in: 0...180, step: 4)
        Toggle("描边", isOn: $stroke)
        Toggle("阴影", isOn: $shadow)
        LabeledContent("背景不透明度") { Slider(value: $opacity, in: 0...1) }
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
