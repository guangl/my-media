import MyMediaUI
import SwiftUI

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
  static func phoneClearance(footer: CGFloat) -> CGFloat {
    max(36, footer + 12)
  }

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

extension EnvironmentValues {
  @Entry var captionClearance: CGFloat = 0
}

struct CaptionLabel: View {
  @Environment(\.captionClearance) private var clearance
  let text: String
  var preview = false
  private let script = CaptionScript.original
  private let size = CaptionAppearance.size
  private let inset = 12.0
  private let color = "白色"
  private let font = "默认"
  private let stroke = true
  private let shadow = CaptionAppearance.shadow
  private let opacity = CaptionAppearance.backgroundOpacity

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
    .padding(4).background(.black.opacity(opacity)).padding(
      .bottom, preview ? 0 : max(inset, clearance)
    )
    .allowsHitTesting(false)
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
        delay: player.subtitleDelay, rate: player.captionRate, duration: info.duration
      )
      .id(info.session + player.subtitle + "-\(player.captionGeneration)")
    }
  }
}
