#if os(macOS)
  import AppKit
  import Observation
  import SwiftUI
  import Testing

  @testable import MyMediaUI

  @MainActor @Observable private final class SwitchSelection {
    var enabled = false
  }

  @MainActor
  struct MediaSwitchTests {
    @Test(arguments: [ColorScheme.light, .dark])
    func inactiveSwitchKeepsItsBlueTrackAndMovesTheThumb(_ scheme: ColorScheme) throws {
      func sample(_ isOn: Bool, _ left: Bool, direction: LayoutDirection = .leftToRight) throws
        -> [Int]
      {
        let toggle = Toggle("开关", isOn: .constant(isOn))
          .labelsHidden().toggleStyle(MediaSwitchStyle())
          .controlSize(.regular)
          .environment(\.layoutDirection, direction)
          .environment(\.colorScheme, scheme)
          .environment(\.appearsActive, false)
        let image = try #require(ImageRenderer(content: toggle).cgImage)
        let column = left ? 7 : image.width - 8
        // Read sRGB bytes directly. AppKit's calibrated NSColor adds a second conversion.
        let bitmap = NSBitmapImageRep(cgImage: image)
        var pixel = [Int](repeating: 0, count: bitmap.samplesPerPixel)
        bitmap.getPixel(&pixel, atX: column, y: image.height / 2 - 4)
        return Array(pixel.prefix(3))
      }
      let off = try sample(false, false)
      let rgb = scheme == .light ? [36, 91, 212] : [134, 181, 255]
      #expect(try sample(true, true) == rgb)
      #expect(abs(off[0] - off[2]) < 16)
      #expect(try sample(false, true) == [255, 255, 255])
      #expect(try sample(true, false) == [255, 255, 255])
      #expect(try sample(true, true, direction: .rightToLeft) == [255, 255, 255])
      #expect(try sample(false, false, direction: .rightToLeft) == [255, 255, 255])
    }

    @Test(ExclusiveAppKitInput())
    func draggingPastTheMidpointSwitchesOnce() async throws {
      @Bindable var value = SwitchSelection()
      let panel = SubscriptionWindow(
        Toggle("全屏启动", isOn: $value.enabled)
          .labelsHidden().toggleStyle(MediaSwitchStyle())
          .frame(maxWidth: .infinity, maxHeight: .infinity))
      defer { panel.close() }
      let bounds = try #require(panel.window.contentView?.bounds)
      func drag(_ from: CGFloat, _ destination: CGFloat) throws {
        let phases: [(NSEvent.EventType, CGFloat)] = [
          (.leftMouseDown, from), (.leftMouseDragged, (from + destination) / 2),
          (.leftMouseDragged, destination), (.leftMouseUp, destination),
        ]
        for (type, offset) in phases {
          let point = CGPoint(x: bounds.midX + offset, y: bounds.midY)
          let event = try #require(
            NSEvent.mouseEvent(
              with: type, location: point, modifierFlags: [],
              timestamp: ProcessInfo.processInfo.systemUptime,
              windowNumber: panel.window.windowNumber,
              context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
          panel.window.sendEvent(event)
        }
      }
      try drag(-9, 9)
      try await panel.wait("drag switch on") { value.enabled }
      try drag(9, 4)
      try await panel.wait("small drag stays on") { value.enabled }
      try drag(9, -9)
      try await panel.wait("drag switch off") { !value.enabled }
    }

    @Test(ExclusiveAppKitInput())
    func clickingTheTrackChangesTheBindingOnceAndRespectsDisabled() async throws {
      @Bindable var value = SwitchSelection()
      for disabled in [false, true] {
        let panel = SubscriptionWindow(
          Toggle("全屏启动", isOn: $value.enabled)
            .labelsHidden().toggleStyle(MediaSwitchStyle()).disabled(disabled)
            .frame(maxWidth: .infinity, maxHeight: .infinity))
        defer { panel.close() }
        let bounds = try #require(panel.window.contentView?.bounds)
        let point = CGPoint(x: bounds.midX, y: bounds.midY)
        try panel.click(point)
        try await panel.wait("switch click") { value.enabled == !disabled }
        try panel.click(point)
        try await panel.wait("switch off") { !value.enabled }
      }
    }
  }
#endif
