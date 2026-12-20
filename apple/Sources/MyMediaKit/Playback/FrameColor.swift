import CoreGraphics
import QuartzCore
import SwiftUI

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

// libmpv software output supplies RGB code values. Label only known
// primaries and transfer functions, and fall back to sRGB for unknown sources.
struct FrameColor {
  let name: CFString
  let hdr: Bool

  init(primaries: String?, transfer: String?) {
    switch (primaries, transfer) {
    case ("bt.2020", "pq"):
      name = CGColorSpace.itur_2100_PQ
      hdr = true
    case ("bt.2020", "hlg"):
      name = CGColorSpace.itur_2100_HLG
      hdr = true
    case ("bt.709", "bt.1886"), ("bt.709", "bt.709"):
      name = CGColorSpace.itur_709
      hdr = false
    default:
      name = CGColorSpace.sRGB
      hdr = false
    }
  }

  func mapped(_ frame: CGImage, peak: Double = 0) -> CGImage {
    guard hdr else { return frame }
    // Prefer the reported signal peak. When absent, assume 1,000-nit
    // content with a 203-nit reference white.
    let ratio = peak.isFinite && (1.0...100.0).contains(peak) ? peak : 1000.0 / 203.0
    return CGImageCreateCopyWithContentHeadroom(Float(ratio), frame) ?? frame
  }
}
// Ask the compositor for an integer multiple of the playback rate. macOS
// owns the physical display mode and can choose another supported rate.
struct FrameCadence {
  static func preferred(fps: Double, speed: Double, maximum: Int) -> Float {
    let ceiling = Double(max(1, maximum))
    let rate = fps * speed
    guard rate.isFinite && rate >= 1 else { return Float(ceiling) }
    return Float(min(ceiling, max(1, (ceiling / rate).rounded(.down)) * rate))
  }
}

#if os(iOS)
  struct PlaybackDisplayLink: UIViewRepresentable {
    let model: PlayerModel
    func makeUIView(context: Context) -> Surface { Surface() }
    func updateUIView(_ view: Surface, context: Context) { view.bind(model) }
    static func dismantleUIView(_ view: Surface, coordinator: ()) { view.stop() }
    final class Surface: UIView {
      private weak var player: PlayerModel?
      private var link: CADisplayLink?
      func bind(_ model: PlayerModel) {
        player = model
        guard window != nil, model.mpv != nil else {
          stop()
          return
        }
        if link == nil {
          let display = CADisplayLink(target: self, selector: #selector(refresh))
          display.add(to: .main, forMode: .common)
          link = display
        }
        let maximum = window?.windowScene?.screen.maximumFramesPerSecond ?? 60
        let fps = FrameCadence.preferred(
          fps: model.info?.fps ?? 0, speed: model.actualSpeed, maximum: maximum)
        link?.preferredFrameRateRange = CAFrameRateRange(
          minimum: min(24, fps), maximum: Float(maximum), preferred: fps)
      }
      override func didMoveToWindow() {
        super.didMoveToWindow()
        if let player { bind(player) }
      }
      @objc private func refresh() {
        guard let player, !player.paused else { return }
        player.mpv?.lastDisplayTick = .now
        player.draw()
      }
      func stop() {
        link?.invalidate()
        link = nil
        player?.mpv?.lastDisplayTick = nil
      }
    }
  }
#else
  struct PlaybackDisplayLink: NSViewRepresentable {
    let model: PlayerModel

    func makeNSView(context: Context) -> Surface { Surface() }
    func updateNSView(_ view: Surface, context: Context) {
      view.bind(model, fps: model.info?.fps ?? 0, speed: model.actualSpeed)
    }

    static func dismantleNSView(_ view: Surface, coordinator: ()) { view.stop() }

    final class Surface: NSView {
      private weak var model: PlayerModel?
      private weak var engine: MPV?
      private var link: CADisplayLink?
      private var rate = Float.zero

      func bind(_ model: PlayerModel, fps: Double, speed: Double) {
        if engine !== model.mpv {
          stop()
          engine = model.mpv
        }
        self.model = model
        guard let window, engine != nil else { return }
        let maximum = window.screen?.maximumFramesPerSecond ?? 60
        let target = FrameCadence.preferred(fps: fps, speed: speed, maximum: maximum)
        if link == nil {
          let display = displayLink(target: self, selector: #selector(refresh))
          display.add(to: .main, forMode: .common)
          link = display
        }
        if target != rate {
          rate = target
          link?.preferredFrameRateRange = CAFrameRateRange(
            minimum: min(24, target), maximum: Float(maximum), preferred: target)
        }
      }

      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
          stop()
        } else if let model {
          bind(model, fps: model.info?.fps ?? 0, speed: model.actualSpeed)
        }
      }

      @objc private func refresh() {
        guard let model else { return }
        if !model.paused {
          engine?.lastDisplayTick = .now
          model.draw()
        }
      }

      func stop() {
        link?.invalidate()
        link = nil
        rate = 0
        engine?.lastDisplayTick = nil
      }
    }
  }
#endif

extension PlayerModel {
  // Preserve the original sample descriptions, RPU and HDR10+ metadata
  // for the system decoder instead of converting dynamic HDR to RGB first.
  static func useSystem(_ clip: Clip, mode: String, software: Bool, local: Bool = false) -> Bool {
    if mode == "audio" || mode == "remux" { return true }
    if software { return false }
    let format = (clip.path as NSString).pathExtension.lowercased()
    let details = clip.technical.lowercased()
    if details.contains("dolby vision") || details.contains("hdr10+") {
      // An offline Matroska or transport stream cannot be remuxed by the server.
      return ["mov", "mp4", "m4v"].contains(format) || !local
    }
    guard ["mp4", "mov", "m4v"].contains(format) else { return false }
    if details.contains("hevc") || details.contains("hdr") || details.contains("hlg") {
      return true
    }
    #if os(iOS)
      return details.contains("h264") || details.isEmpty
    #else
      return false
    #endif
  }
}

#if os(macOS)
  @MainActor final class CinemaDisplay {
    private var original: (id: CGDirectDisplayID, mode: CGDisplayMode, applied: Int32)?
    static func cadenceError(_ rate: Double, fps: Double) -> Double {
      guard rate.isFinite, fps.isFinite, rate > 0, fps >= 1 else { return .infinity }
      return abs(rate - max(1, (rate / fps).rounded()) * fps)
    }

    func match(_ screen: NSScreen?, fps: Double) {
      guard
        let number = screen?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")]
          as? NSNumber,
        (10...120).contains(fps)
      else {
        restore()
        return
      }
      let id = number.uint32Value
      if let original, original.id != id { restore() }
      guard CGDisplayIsInMirrorSet(id) == 0,
        let current = CGDisplayCopyDisplayMode(id), current.refreshRate > 0
      else { return }
      if let original, original.applied != current.ioDisplayModeID {
        // Respect a manual switch during playback.
        self.original = nil
        return
      }
      let error = Self.cadenceError(current.refreshRate, fps: fps)
      guard error > 0.02, let modes = CGDisplayCopyAllDisplayModes(id, nil) as? [CGDisplayMode]
      else { return }
      let matches = modes.filter {
        $0.isUsableForDesktopGUI() && $0.width == current.width && $0.height == current.height
          && $0.pixelWidth == current.pixelWidth && $0.pixelHeight == current.pixelHeight
          && $0.ioFlags == current.ioFlags && Self.cadenceError($0.refreshRate, fps: fps) < 0.02
      }
      guard let target = matches.max(by: { $0.refreshRate < $1.refreshRate }) else {
        restore()
        return
      }
      if CGDisplaySetDisplayMode(id, target, nil) == .success {
        original = (id, original?.mode ?? current, target.ioDisplayModeID)
      }
    }
    func restore() {
      guard let original else { return }
      self.original = nil
      if CGDisplayCopyDisplayMode(original.id)?.ioDisplayModeID == original.applied {
        CGDisplaySetDisplayMode(original.id, original.mode, nil)
      }
    }
  }

  struct DisplayAdaptation: ViewModifier {
    let window: NSWindow?
    let fullscreen: Bool
    let model: PlayerModel
    @Binding var sdr: Bool
    @AppStorage("matchCinemaDisplay") private var match = false
    @State private var display = CinemaDisplay()
    @State private var screen: NSScreen?
    func body(content: Content) -> some View {
      let target = match && fullscreen ? (model.info?.fps ?? 0) * model.speed : 0
      content
        .onChange(of: window, initial: true) { screen = window?.screen }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didChangeScreenNotification))
      { note in
        if note.object as? NSWindow === window { screen = window?.screen }
      }
        .onChange(of: screen, initial: true) {
          sdr = (screen?.maximumPotentialExtendedDynamicRangeColorComponentValue ?? 1) <= 1
        }
        .task(id: Request(screen: screen?.localizedName, fps: target)) {
          guard target > 0 else {
            display.restore()
            return
          }
          do { try await Task.sleep(for: .milliseconds(650)) } catch { return }
          display.match(window?.screen, fps: target)
        }.onDisappear { display.restore() }
    }
    private struct Request: Equatable {
      let screen: String?
      let fps: Double
    }
  }
#endif
