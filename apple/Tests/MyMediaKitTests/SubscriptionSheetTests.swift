#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  private struct TestSheetHost: View {
    @State private var showing = false
    let blocked: Bool
    var body: some View {
      Color.clear.onAppear { showing = true }
        .mediaSheet(isPresented: $showing) {
          Text("管理订阅").frame(width: 280, height: 180).mediaDismissDisabled(blocked)
        }
    }
  }

  extension SubscriptionInteractionTests {
    func clickBackground(_ window: NSWindow) throws {
      let event = try #require(
        NSEvent.mouseEvent(
          with: .leftMouseDown, location: NSPoint(x: 24, y: 24), modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
      NSApp.sendEvent(event)
    }

    @Test func mediaSheetBackgroundClosesPosterEditorWithoutChangingSubscription() async throws {
      let fixture = SubscriptionFixture()
      let screen = SubscriptionWindow(SubscriptionsView(service: fixture.service))
      defer { screen.close() }
      try await screen.wait("poster wall") { screen.fields.count == 1 && screen.rows >= 4 }
      try screen.press(row: screen.rows - 1, fromStart: 90)
      try await screen.wait("manage subscription") { screen.window.attachedSheet != nil }
      try clickBackground(screen.window)
      try await screen.wait("editor dismissed") { screen.window.attachedSheet == nil }
      #expect(fixture.requests("delete").isEmpty)
      #expect(fixture.requests("toggle").isEmpty)
    }

    @Test func mediaSheetBackgroundClosesOnlyIdleSheet() async throws {
      for blocked in [false, true] {
        let screen = SubscriptionWindow(TestSheetHost(blocked: blocked))
        defer { screen.close() }
        let parent = screen.window
        try await screen.wait("sheet attached") { parent.attachedSheet != nil }
        let sheet = try #require(parent.attachedSheet)
        try clickBackground(parent)
        if blocked {
          try await Task.sleep(for: .milliseconds(350))
          #expect(parent.attachedSheet === sheet)
          parent.endSheet(sheet)
        } else {
          try await screen.wait("outside click closes sheet") { parent.attachedSheet == nil }
        }
      }
    }
  }
#endif
