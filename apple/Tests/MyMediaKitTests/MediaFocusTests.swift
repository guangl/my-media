#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaUI

  @MainActor
  struct MediaFocusTests {
    private func capture(_ view: NSView, in area: CGRect) async throws -> NSBitmapImageRep {
      try await Task.sleep(for: .milliseconds(140))
      view.layoutSubtreeIfNeeded()
      let image = try #require(view.bitmapImageRepForCachingDisplay(in: area))
      view.cacheDisplay(in: area, to: image)
      return image
    }

    @Test func roundFocusHasNoSquareEndsAndLeavesTheCenterClear() {
      for size in [CGSize(width: 25, height: 25), CGSize(width: 46, height: 28)] {
        let bounds = CGRect(origin: .zero, size: size)
        let radius = size.height / 2
        let path = MediaFocusOutline(radius: .infinity, thickness: 1.75).path(in: bounds)
        #expect(!path.contains(CGPoint(x: bounds.midX, y: bounds.midY), eoFill: true))
        #expect(path.contains(CGPoint(x: bounds.midX, y: 0.75), eoFill: true))
        #expect(path.contains(CGPoint(x: 0.75, y: bounds.midY), eoFill: true))
        // Tangents on a capsule must not extend into a straight rectangular cap.
        #expect(!path.contains(CGPoint(x: radius * 0.55, y: 0.25), eoFill: true))
        #expect(!path.contains(CGPoint(x: 0.25, y: radius * 0.55), eoFill: true))
      }
    }

    @Test(
      ExclusiveAppKitInput(),
      .enabled("Requires keyboard navigation") {
        await MainActor.run { NSApplication.shared.isFullKeyboardAccessEnabled }
      })
    func playerTimeFocusLeavesTheNumbersClear() async throws {
      let time = Button("−00:11") {}.buttonStyle(PlayerButtonStyle(inline: true))
        .font(.system(size: 12, weight: .medium).monospacedDigit())
        .foregroundStyle(.white).environment(\.colorScheme, .dark)
        .frame(maxWidth: .infinity, maxHeight: .infinity).background(.black)
      let host = SubscriptionWindow(time, width: 160)
      defer { host.close() }
      let window = host.window
      let view = try #require(window.contentView)
      window.recalculateKeyViewLoop()
      window.makeFirstResponder(nil)
      let area = CGRect(x: 0, y: view.bounds.midY - 24, width: view.bounds.width, height: 48)
      let idle = try await capture(view, in: area)
      window.selectNextKeyView(nil)
      let focused = try await capture(view, in: area)
      let center = idle.pixelsWide / 2
      let changed = (0..<idle.pixelsHigh).filter { row in
        idle.colorAt(x: center, y: row) != focused.colorAt(x: center, y: row)
      }
      let scale = CGFloat(idle.pixelsHigh) / area.height
      let start = CGFloat(try #require(changed.first)) / scale
      let end = CGFloat(try #require(changed.last)) / scale
      // A single underline sits outside the text. A capsule also crosses the top of the numbers.
      #expect(end - start <= 3)
      #expect(abs(start - area.height / 2) >= 10)
    }

    @Test(
      ExclusiveAppKitInput(),
      .enabled("Requires keyboard navigation") {
        await MainActor.run { NSApplication.shared.isFullKeyboardAccessEnabled }
      })
    func tabHighlightsOnlyTheIndicatorAndSkipsDisabledChoices() async throws {
      let row = MediaRadioGroup(
        "画质", selection: .constant(2),
        options: [
          MediaOption(0, "跟随原始画质"), MediaOption(1, "不可用", disabled: true),
          MediaOption(2, "节省流量"),
        ]
      ).frame(maxWidth: .infinity, maxHeight: .infinity)
      let host = SubscriptionWindow(row, width: 520)
      defer { host.close() }
      let window = host.window
      let view = try #require(window.contentView)
      window.recalculateKeyViewLoop()
      window.makeFirstResponder(nil)
      let area = CGRect(x: 0, y: view.bounds.midY - 32, width: view.bounds.width, height: 64)
      let idle = try await capture(view, in: area)
      window.selectNextKeyView(nil)
      let focused = try await capture(view, in: area)
      let first = try #require(window.firstResponder as? NSView)
      let rect = first.convert(first.bounds, to: view)
      let scale = CGFloat(idle.pixelsWide) / area.width
      // Scan the center line for a ring around the dot, never around the entire label.
      let changed = (0..<idle.pixelsWide).filter { column in
        let line = idle.pixelsHigh / 2
        return idle.colorAt(x: column, y: line) != focused.colorAt(x: column, y: line)
      }
      let start = CGFloat(try #require(changed.first)) / scale
      let end = CGFloat(try #require(changed.last)) / scale
      #expect(start < rect.minX && end > rect.minX + 18)
      #expect(end - start < 30)
      window.selectNextKeyView(nil)
      try await host.wait("skip disabled radio") { window.firstResponder !== first }
      let next = try #require(window.firstResponder as? NSView)
      #expect(next.convert(next.bounds, to: view).minX > rect.maxX + 50)
      window.selectPreviousKeyView(nil)
      try await host.wait("return to first radio") { window.firstResponder === first }
    }
  }
#endif
