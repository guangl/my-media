#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaUI

  private struct PlayerPreview: View {
    let playback: GalleryPlayback
    var body: some View {
      VStack(spacing: 0) {
        GalleryPlayer(playback: playback)
        Spacer(minLength: 0)
      }
      .playerMenus(
        playback.panel, dismiss: { playback.panel = nil },
        menu: { GalleryPlayerMenu(playback: playback, panel: $0) })
    }
  }

  @MainActor
  struct PlayerMenuTests {
    @Test func scrollMarginsAlwaysLeaveCompleteOptionsVisible() {
      let row: CGFloat = 34
      let speed = CGFloat(PlaybackRateChoices.rates.count) * row
      #expect(PlayerOptionMetrics.viewport(content: speed, available: 400) == speed)
      #expect(PlayerOptionMetrics.viewport(content: 12 * row, available: 500) == 10 * row)
      let timer = 14 * row + 18.5
      #expect(PlayerOptionMetrics.viewport(content: timer, available: 364) == 9 * row + 18.5)
      #expect(PlayerOptionMetrics.viewport(content: speed, available: 210) == 5 * row)
      #expect(PlayerOptionMetrics.viewport(content: speed, available: 10) == 0)
    }

    @Test(
      ExclusiveAppKitInput(),
      .enabled("Requires keyboard navigation") {
        await MainActor.run { NSApplication.shared.isFullKeyboardAccessEnabled }
      })
    func escapeDismissesTheMenuAndKeepsTheOriginatingButtonFocused() async throws {
      let playback = GalleryPlayback()
      let host = SubscriptionWindow(PlayerPreview(playback: playback), width: 620)
      defer { host.close() }
      let window = host.window
      window.recalculateKeyViewLoop()
      window.makeFirstResponder(nil)
      for item in [PlayerMenuPanel.episodes, .speed, .timer] {
        window.selectNextKeyView(nil)
        let trigger = try #require(window.firstResponder as? NSView)
        playback.panel = item
        try await host.wait("show menu") { !host.controls(NSScrollView.self).isEmpty }
        for type in [NSEvent.EventType.keyDown, .keyUp] {
          let escape = try #require(
            NSEvent.keyEvent(
              with: type, location: .zero, modifierFlags: [],
              timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
              context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}",
              isARepeat: false, keyCode: 53))
          window.sendEvent(escape)
        }
        try await host.wait("close menu") { playback.panel == nil }
        #expect(window.firstResponder === trigger)
      }
    }

    @Test func menusFollowTheButtonWhenTheBarMovesAndClampToNarrowWindows() {
      let viewport = CGSize(width: 680, height: 480)
      let top = CGRect(x: 34, y: 16, width: 112, height: 36)
      let speed = CGRect(x: 68, y: 16, width: 44, height: 36)
      let below = PlayerMenuPlacement(.speed, viewport: viewport, bar: top, button: speed)
      #expect(!below.opensUp)
      #expect(below.frame.minY == top.maxY + 10)
      #expect(below.frame.midX == speed.midX)
      #expect(below.frame.width == 156)
      #expect(below.pivot == .top)

      let bottom = top.offsetBy(dx: 500, dy: 400)
      let timer = CGRect(x: bottom.maxX - 34, y: bottom.minY, width: 34, height: 36)
      let above = PlayerMenuPlacement(.timer, viewport: viewport, bar: bottom, button: timer)
      #expect(above.opensUp)
      #expect(above.frame.maxY == bottom.minY - 10)
      #expect(above.frame.maxX == viewport.width - 12)
      #expect(above.pivot.y == 1)
      #expect(above.frame.minX + above.pivot.x * above.frame.width == timer.midX)

      let narrow = PlayerMenuPlacement(
        .episodes, viewport: CGSize(width: 290, height: 240), bar: top, button: speed)
      #expect(narrow.frame.minX == 12 && narrow.frame.maxX == 278)
      #expect(narrow.frame.maxY == 228)
    }

    @Test(ExclusiveAppKitInput())
    func previewOpensAtTheButtonAndSwitchesMenusWithoutAnExtraClick() async throws {
      let playback = GalleryPlayback()
      let host = SubscriptionWindow(PlayerPreview(playback: playback), width: 620)
      defer { host.close() }
      let bounds = try #require(host.window.contentView?.bounds)
      let speed = CGPoint(x: 72, y: bounds.maxY - 34)
      try host.click(speed)
      try await host.wait("speed options") {
        playback.panel == .speed && !host.controls(NSScrollView.self).isEmpty
      }
      let scroll = try #require(host.controls(NSScrollView.self).first)
      let menu = scroll.convert(scroll.bounds, to: nil)
      #expect(menu.minX <= speed.x && speed.x <= menu.maxX)
      #expect(menu.maxY < speed.y && speed.y - menu.maxY < 48)
      #expect(menu.width == 156)
      #expect(menu.height >= 34 * CGFloat(PlaybackRateChoices.rates.count))
      try host.click(CGPoint(x: 111, y: speed.y))
      try await host.wait("timer replaces speed") { playback.panel == .timer }
      let timer = try #require(host.controls(NSScrollView.self).first)
      let list = try #require(timer.documentView)
      let visible = timer.documentVisibleRect
      #expect(abs(list.bounds.maxY - visible.maxY) < 1)
      #expect(abs(visible.minY - 5 * PlayerOptionMetrics.rowHeight) < 1)
      try host.click(CGPoint(x: 33, y: speed.y))
      try await host.wait("episodes replace timer") { playback.panel == .episodes }
      try host.click(CGPoint(x: bounds.maxX - 10, y: bounds.midY))
      try await host.wait("outside click closes menu") { playback.panel == nil }
      try host.click(speed)
      try await host.wait("speed reopens") { playback.panel == .speed }
      // The fifth 34-point row is 1.5×.
      try host.click(CGPoint(x: menu.midX, y: menu.maxY - 34 * 4 - 17))
      try await host.wait("rate changes and menu closes") {
        playback.speed == 1.5 && playback.panel == nil
      }
    }
  }
#endif
