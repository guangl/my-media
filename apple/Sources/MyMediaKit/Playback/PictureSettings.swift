import AVKit
import SwiftUI

extension PlayerScreen {
  @ViewBuilder var videoSurface: some View {
    ZStack {
      Color.clear
      if player.engine == "apple" {
        #if os(iOS)
          InlinePlayer(model: player, standardRange: standardRange).id(revision).allowsHitTesting(
            false)
        #else
          VideoPlayer(player: player.native).allowedDynamicRange(standardRange ? .standard : .high)
            .allowsHitTesting(false)
        #endif
      }
      if player.mpv != nil { PlaybackDisplayLink(model: player).allowsHitTesting(false) }
      if let image = player.image {
        Image(decorative: image, scale: 1)
          .allowedDynamicRange(standardRange ? .standard : .high).resizable().scaledToFit()
      }
    }
  }
}

struct PictureSettings: Equatable {
  var fill = UserDefaults.standard.bool(forKey: "videoFill")
  var automaticCrop = false
  var angle = 0
  var zoom = 1.0
  var horizontal = 0.0
  var vertical = 0.0
  var brightness = 0.0
  var saturation = 1.0
  var contrast = 1.0

  func scale(view: CGSize, video: CGSize) -> CGFloat {
    guard view.width > 0, view.height > 0, video.width > 0, video.height > 0 else { return zoom }
    let landscape = angle % 180 == 0
    let width = view.width / (landscape ? video.width : video.height)
    let height = view.height / (landscape ? video.height : video.width)
    let original = min(view.width / video.width, view.height / video.height)
    return zoom * (fill ? max(width, height) : min(width, height)) / original
  }
}

struct PictureEffect: ViewModifier {
  @Environment(\.displayScale) private var displayScale
  let settings: PictureSettings
  let player: PlayerModel

  private func pixelSize(_ size: CGSize) -> CGSize {
    let zoom = displayScale * max(1, settings.zoom)
    let rotated = settings.angle % 180 != 0
    return CGSize(
      width: (rotated ? size.height : size.width) * zoom,
      height: (rotated ? size.width : size.height) * zoom)
  }

  private var videoSize: CGSize {
    if let image = player.image { return CGSize(width: image.width, height: image.height) }
    return player.native.currentItem?.presentationSize ?? .zero
  }

  func body(content: Content) -> some View {
    GeometryReader { proxy in
      content.frame(width: proxy.size.width, height: proxy.size.height)
        .rotationEffect(.degrees(Double(settings.angle)))
        .scaleEffect(settings.scale(view: proxy.size, video: videoSize))
        .offset(x: settings.horizontal * proxy.size.width, y: settings.vertical * proxy.size.height)
        .brightness(settings.brightness)
        .contrast(settings.contrast)
        .saturation(settings.saturation)
        .onChange(of: pixelSize(proxy.size), initial: true) { _, size in
          player.renderPixels = size
        }
    }.clipped()
  }
}

struct PictureControls: View {
  @Binding var settings: PictureSettings
  @AppStorage("forceStandardRange") private var standardRange = false
  @AppStorage("pictureExpanded") private var expanded = false
  let player: PlayerModel

  var body: some View {
    Section {
      DisclosureGroup("画面调整", isExpanded: $expanded) {
        Toggle("限制为 SDR 动态范围", isOn: $standardRange)
        Toggle("填充屏幕", isOn: $settings.fill)
        if player.engine == "mpv" {
          Toggle("自动裁剪黑边", isOn: $settings.automaticCrop)
        }
        Picker("旋转", selection: $settings.angle) {
          ForEach([0, 90, 180, 270], id: \.self) { Text("\($0)°") }
        }
        adjust("缩放", $settings.zoom, 0.5...3)
        adjust("水平移动", $settings.horizontal, -0.5...0.5)
        adjust("垂直移动", $settings.vertical, -0.5...0.5)
        adjust("亮度", $settings.brightness, -0.5...0.5)
        adjust("对比度", $settings.contrast, 0.5...2)
        adjust("饱和度", $settings.saturation, 0...2)
        Button("恢复原始画面") { settings = PictureSettings() }
      }
    }
  }

  private func adjust(_ title: String, _ value: Binding<Double>, _ range: ClosedRange<Double>)
    -> some View
  {
    LabeledContent(title) {
      Slider(value: value, in: range)
      Text(value.wrappedValue.formatted(.percent.precision(.fractionLength(0))))
        .monospacedDigit().frame(minWidth: 55)
    }
  }
}

struct PlaybackMetrics: View {
  let player: PlayerModel
  let info: SessionInfo

  var body: some View {
    if info.fps > 0 { Text(String(format: "片源 %.2f fps", info.fps)) }
    if let mpv = player.mpv {
      TimelineView(.periodic(from: .now, by: 1)) { _ in
        VStack(alignment: .leading) {
          if let depth = player.image?.bitsPerComponent { Text("渲染精度　\(depth) 位 / 通道") }
          #if os(macOS)
            if let route = AudioRoute.current() {
              Text("系统输出　\(route.name) · \(route.channels) 声道")
            }
          #endif
          if let transfer = mpv.text("video-out-params/gamma"),
            let primaries = mpv.text("video-out-params/primaries")
          {
            Text("色彩　" + primaries + " · " + transfer.uppercased())
          }
          let decoded = mpv.number("estimated-vf-fps")
          if decoded > 0 { Text(String(format: "解码输出 %.2f fps", decoded)) }
          if let decoder = mpv.text("video-codec") { Text("解码器　" + decoder) }
          if let hardware = mpv.text("hwdec-current") {
            Text(hardware == "no" ? "软件解码" : "硬件解码　" + hardware)
          }
          let dropped = mpv.number("frame-drop-count")
          if dropped >= 0 { Text("显示丢帧　\(Int(dropped))") }
          if let channels = mpv.text("audio-out-params/hr-channels"),
            let rate = mpv.text("audio-out-params/samplerate")
          {
            let format = mpv.text("audio-out-params/format") ?? ""
            Text("音频输出　\(channels) · \(rate) Hz · \(format)")
          }
        }
      }
    }
    #if os(iOS)
      TimelineView(.periodic(from: .now, by: 1)) { _ in
        let audio = AVAudioSession.sharedInstance()
        let routes = audio.currentRoute.outputs
        let output = routes.map(\.portName).joined(separator: "、")
        if !output.isEmpty {
          Text("音频输出　\(output) · \(audio.outputNumberOfChannels) 声道 · \(Int(audio.sampleRate)) Hz")
          Text("输出上限　\(audio.maximumOutputNumberOfChannels) 声道")
          Text(routes.contains(where: \.isSpatialAudioEnabled) ? "空间音频已开启" : "当前未启用空间音频")
        }
      }
    #endif
  }
}
