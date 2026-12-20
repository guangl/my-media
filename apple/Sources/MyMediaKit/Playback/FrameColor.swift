import CoreGraphics
import QuartzCore
import SwiftUI

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

#if os(macOS)
  @MainActor final class CinemaDisplay {
    private struct DisplayChange {
      let id: CGDirectDisplayID
      let mode: CGDisplayMode
      let applied: Int32
    }
    private var original: DisplayChange?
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
        original = DisplayChange(
          id: id, mode: original?.mode ?? current, applied: target.ioDisplayModeID)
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
