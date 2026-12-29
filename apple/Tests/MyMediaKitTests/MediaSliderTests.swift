import Foundation
import SwiftUI
import Testing

@testable import MyMediaUI

#if os(macOS)
  import AppKit
#endif

@MainActor
struct MediaSliderTests {
  @Test func readoutUsesTheDisplayedUnitAndLocale() {
    let locale = Locale(identifier: "zh-Hans")
    let opacity = MediaSlider("背景不透明度", value: .constant(0.6234), unit: "%", displayScale: 100)
    #expect(opacity.formatted(0, locale: locale) == "0%")
    #expect(opacity.formatted(0.6234, locale: locale) == "62%")
    #expect(opacity.formatted(1, locale: locale) == "100%")
    let blur = MediaSlider(
      "模糊程度", value: .constant(13.09), in: 0...30, unit: "pt", fractionDigits: 1)
    #expect(blur.formatted(13.09, locale: locale) == "13.1 pt")
    #expect(blur.formatted(13.09, locale: Locale(identifier: "de")) == "13,1 pt")
    let ratio = MediaSlider("比例", value: .constant(0.34))
    #expect(ratio.formatted(0.34, locale: locale) == "0.34")
  }

  @Test func successiveTicksKeepDistinctReadoutsAfterScaling() {
    let locale = Locale(identifier: "en_US")
    let fine = MediaSlider("比例", value: .constant(0.001), step: 0.001)
    #expect(fine.formatted(0.001, locale: locale) == "0.001")
    #expect(fine.formatted(0.002, locale: locale) == "0.002")
    let offset = MediaSlider("偏移", value: .constant(0.1), in: 0.1...2.1, step: 1)
    #expect(offset.formatted(1.1, locale: locale) == "1.1")
    let scaled = MediaSlider("进度", value: .constant(0.29), step: 0.29, unit: "%", displayScale: 100)
    #expect(scaled.formatted(0.29, locale: locale) == "29%")
  }

  #if os(macOS)
    @Test func readoutMovesAboveTheTrackOnNarrowScreensAndAtLargeSizes() {
      let row = MediaSlider("背景不透明度", value: .constant(0.5), unit: "%", displayScale: 100)
      let regular = NSHostingView(rootView: row.frame(width: 420)).fittingSize
      let narrow = NSHostingView(rootView: row.frame(width: 190)).fittingSize
      let large = NSHostingView(
        rootView: row.frame(width: 420).dynamicTypeSize(.accessibility3)
      ).fittingSize
      #expect(narrow.width == 190)
      #expect(regular.height >= MediaMetrics.height)
      #expect(narrow.height > regular.height)
      #expect(large.height > regular.height)
    }

    @Test(arguments: [ColorScheme.light, .dark])
    func inactiveTrackKeepsTheDefaultAndCustomTint(_ scheme: ColorScheme) async throws {
      let green = scheme == .light ? [0.1, 0.35, 0.15] : [0.2, 0.8, 0.3]
      for tint: [Double]? in [nil, green] {
        let slider = MediaSlider("背景不透明度", value: .constant(0.7), unit: "%", displayScale: 100)
          .environment(\.colorScheme, scheme)
          .environment(\.mediaTint, tint)
          .environment(\.appearsActive, false)
        let panel = SubscriptionWindow(
          slider.frame(maxHeight: .infinity, alignment: .bottom), width: 190)
        defer { panel.close() }
        let host = try #require(panel.window.contentView)
        try await Task.sleep(for: .milliseconds(50))
        // The platform track isn't included in a SwiftUI ImageRenderer snapshot.
        let bitmap = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: bitmap)
        let scale = CGFloat(bitmap.pixelsHigh) / host.bounds.height
        let centerY = bitmap.pixelsHigh - Int(MediaMetrics.height * scale / 2)
        let color = try #require(
          bitmap.colorAt(x: bitmap.pixelsWide / 4, y: centerY)?.usingColorSpace(.sRGB))
        if tint == nil {
          #expect(color.blueComponent - color.redComponent > 0.2)
        } else {
          #expect(color.greenComponent - color.redComponent > 0.1)
          #expect(color.greenComponent > color.blueComponent)
        }
      }
    }

    @Test(ExclusiveAppKitInput())
    func continuousInteractionPreservesFractionalValuesAndHonorsDisabled() async throws {
      var opacity = 0.12345
      let binding = Binding(get: { opacity }, set: { opacity = $0 })
      for disabled in [true, false] {
        let slider = MediaSlider("背景不透明度", value: binding, unit: "%", displayScale: 100)
          .disabled(disabled)
        let panel = SubscriptionWindow(
          slider.frame(maxHeight: .infinity, alignment: .bottom), width: 190)
        defer { panel.close() }
        #expect(opacity == 0.12345)
        try panel.click(CGPoint(x: 142, y: MediaMetrics.height / 2))
        try await panel.wait("slider click") { disabled ? opacity == 0.12345 : opacity > 0.7 }
      }
      #expect(opacity < 0.85)
      #expect(opacity * 100 != (opacity * 100).rounded())
    }

    @Test(ExclusiveAppKitInput())
    func steppedSliderRespondsToTheKeyboardInItsOwnWindow() async throws {
      var amount = 0.5
      let binding = Binding(get: { amount }, set: { amount = $0 })
      let slider = MediaSlider("比例", value: binding, step: 0.1)
      let panel = SubscriptionWindow(
        slider.frame(maxHeight: .infinity, alignment: .bottom), width: 190)
      defer { panel.close() }
      try panel.click(CGPoint(x: 142, y: MediaMetrics.height / 2))
      try await panel.wait("stepped selection") { abs(amount - 0.8) < 0.0001 }
      // A borderless test window may not move keyboard focus on mouse down.
      if !(panel.window.firstResponder is NSView) {
        panel.window.selectNextKeyView(nil)
      }
      try await panel.wait("slider keyboard focus") { panel.window.firstResponder is NSView }
      for type in [NSEvent.EventType.keyDown, .keyUp] {
        let event = try #require(
          NSEvent.keyEvent(
            with: type, location: .zero, modifierFlags: [.numericPad, .function],
            timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: panel.window.windowNumber,
            context: nil, characters: "\u{F703}", charactersIgnoringModifiers: "\u{F703}",
            isARepeat: false, keyCode: 124))
        panel.window.sendEvent(event)
      }
      try await panel.wait("right arrow") { abs(amount - 0.9) < 0.0001 }
    }
  #endif
}
