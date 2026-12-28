#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  private struct CanvasProbe: View {
    @State private var identity = UUID()
    let observe: (UUID, CGSize, CGRect) -> Void

    var body: some View {
      Color.black
        .onGeometryChange(for: [CGRect].self) { proxy in
          [proxy.frame(in: .local), proxy.frame(in: .named("player"))]
        } action: { frames in
          observe(identity, frames[0].size, frames[1])
        }
    }
  }

  @Test @MainActor func mountedPhoneCanvasFillsWindowWithoutReplacingPlayer() async throws {
    var identities = Set<UUID>()
    var size = CGSize.zero
    var frame = CGRect.zero
    let content = PhonePlaybackCanvas {
      CanvasProbe { identity, measured, bounds in
        identities.insert(identity)
        size = measured
        frame = bounds
      }
    }.coordinateSpace(name: "player")
    let host = NSHostingView(rootView: content)
    host.sizingOptions = []
    let window = NSWindow(
      contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    let portrait = CGSize(width: 390, height: 844)
    let landscape = CGSize(width: 844, height: 390)
    for viewport in [
      portrait, portrait, landscape, CGSize(width: 430, height: 430), portrait, landscape,
    ] {
      window.setContentSize(viewport)
      host.layoutSubtreeIfNeeded()
      let expected = CGRect(origin: .zero, size: viewport)
      for _ in 0..<50
      where abs(frame.width - viewport.width) > 0.5 || abs(frame.height - viewport.height) > 0.5 {
        try await Task.sleep(for: .milliseconds(10))
      }
      #expect(abs(frame.midX - expected.midX) < 0.5)
      #expect(abs(frame.midY - expected.midY) < 0.5)
      #expect(abs(frame.width - viewport.width) < 0.5)
      #expect(abs(frame.height - viewport.height) < 0.5)
      #expect(size.width == viewport.width)
      #expect(size.height == viewport.height)
      #expect(identities.count == 1)
    }
  }
#endif
