import MediaPlayerCore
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
    max(12, footer + 12)
  }

  static func phoneTransportLift(height: CGFloat, footer: CGFloat) -> CGFloat {
    guard footer > 0 else { return 0 }
    // Leave a line of dialogue between the 64-point transport and the footer.
    let needed = phoneClearance(footer: footer) + 32 + 32 - height / 2
    return max(0, min(needed, height / 2 - 96))
  }

  #if os(macOS)
    static let size = 32.0
  #else
    static let size = 24.0
  #endif
  static let sizeRange = 12...60
  static let shadow = false
  static let backgroundOpacity = 0.0

  static func outlineWidth(for size: Double) -> Double {
    max(1, size * 0.06)
  }
}

extension EnvironmentValues {
  @Entry var captionClearance: CGFloat = 0
}

struct CaptionFrame: View {
  @Environment(\.captionClearance) private var clearance
  let image: CGImage

  // A rendered ASS/PGS frame can also contain signs. Only isolate a short,
  // centered strip of dialogue. Keep the original canvas for anything else.
  static func dialogueStrip(_ image: CGImage) -> CGImage? {
    let columns = 256
    let rows = 144
    guard
      let mask = CGContext(
        data: nil, width: columns, height: rows, bitsPerComponent: 8,
        bytesPerRow: columns, space: CGColorSpaceCreateDeviceGray(),
        bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue),
      let bytes = mask.data?.assumingMemoryBound(to: UInt8.self)
    else { return nil }
    mask.interpolationQuality = .low
    mask.draw(image, in: CGRect(x: 0, y: 0, width: columns, height: rows))
    var left = columns
    var right = 0
    var top = rows
    var bottom = 0
    for index in 0..<(columns * rows) where bytes[index] > 0 {
      let row = index / columns
      guard row >= rows * 3 / 4 else { return nil }
      top = min(top, row)
      bottom = max(bottom, row)
      left = min(left, index % columns)
      right = max(right, index % columns)
    }
    guard bottom > top, abs(left + right - columns) < 12 else { return nil }
    let scaleX = CGFloat(image.width) / CGFloat(columns)
    let scaleY = CGFloat(image.height) / CGFloat(rows)
    let margin = max(0, min(left, columns - right - 1) - 2)
    let start = max(0, top - 2)
    let end = min(rows, bottom + 3)
    return image.cropping(
      to: CGRect(
        x: CGFloat(margin) * scaleX, y: CGFloat(start) * scaleY,
        width: CGFloat(columns - 2 * margin) * scaleX, height: CGFloat(end - start) * scaleY
      ).integral)
  }

  var body: some View {
    #if os(iOS)
      if let strip = Self.dialogueStrip(image) {
        GeometryReader { proxy in
          let fit = min(
            proxy.size.width / CGFloat(image.width), proxy.size.height / CGFloat(image.height))
          let width = min(proxy.size.width * 0.96, CGFloat(strip.width) * fit * 1.25)
          let bars = (proxy.size.height - CGFloat(image.height) * fit) / 2
          Image(decorative: strip, scale: 1).resizable().scaledToFit().frame(width: width)
            .padding(.bottom, max(bars, clearance))
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
        }
      } else {
        original
      }
    #else
      original
    #endif
  }

  private var original: some View {
    Image(decorative: image, scale: 1).resizable().scaledToFit()
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .padding(.bottom, clearance)
  }
}

struct CaptionLabel: View {
  @Environment(\.captionClearance) private var clearance
  let text: String
  var preview = false
  private let script = CaptionScript.original
  @AppStorage("captionSize") private var size = CaptionAppearance.size
  @AppStorage("captionInset") private var inset = 12.0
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
    return SubtitleWindow.format(of: rows[index - 1])?.isPlain == true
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
