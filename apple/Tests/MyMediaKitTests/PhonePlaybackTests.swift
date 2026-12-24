import SwiftUI
import Testing

@testable import MyMediaKit

#if os(iOS)
  import AVKit
  import UIKit
#else
  import AppKit
#endif

#if os(macOS)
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
      #expect(size.width == max(viewport.width, viewport.height))
      #expect(size.height == min(viewport.width, viewport.height))
      #expect(identities.count == 1)
    }
  }
#endif

@Test @MainActor func phoneCanvasRotatesPictureClockwiseOnlyInPortrait() throws {
  for viewport in [CGSize(width: 390, height: 844), CGSize(width: 844, height: 390)] {
    let content = PhonePlaybackCanvas {
      HStack(spacing: 0) {
        Color.white
        Color.black
      }
    }.frame(width: viewport.width, height: viewport.height)
    let image = try #require(ImageRenderer(content: content).cgImage)
    #expect(image.width == Int(viewport.width) && image.height == Int(viewport.height))
    let context = try #require(
      CGContext(
        data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    for column in [10, image.width - 10] {
      for row in [10, image.height - 10] {
        let pixel = try #require(image.cropping(to: CGRect(x: column, y: row, width: 1, height: 1)))
        context.clear(CGRect(x: 0, y: 0, width: 1, height: 1))
        context.draw(pixel, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        let rgba = try #require(context.data).assumingMemoryBound(to: UInt8.self)
        let white = viewport.height > viewport.width ? row == 10 : column == 10
        #expect(rgba[3] == 255)
        #expect(rgba[0] == (white ? 255 : 0))
      }
    }
  }
}

#if os(iOS)
  private final class PickerTouch: UILongPressGestureRecognizer {
    var phase: UIGestureRecognizer.State = .possible
    var point = CGPoint(x: 22, y: 22)
    override var state: UIGestureRecognizer.State {
      get { phase }
      set { phase = newValue }
    }
    override func location(in view: UIView?) -> CGPoint { point }
  }

  @Test @MainActor func routePickerDragReentryAndCancellationReleaseFeedback() {
    var presses: [Bool] = []
    var presentations: [Bool] = []
    let picker = PlayerRoutePicker(
      changed: { presentations.append($0) }, touch: { presses.append($0) })
    let coordinator = picker.makeCoordinator()
    let view = AVRoutePickerView(frame: CGRect(x: 0, y: 0, width: 44, height: 44))
    let touch = PickerTouch()
    view.addGestureRecognizer(touch)
    for end in [UIGestureRecognizer.State.ended, .cancelled, .failed] {
      presses.removeAll()
      touch.phase = .began
      coordinator.track(touch)
      touch.phase = .changed
      touch.point.x = 45
      coordinator.track(touch)
      touch.point.x = 22
      coordinator.track(touch)
      touch.phase = end
      coordinator.track(touch)
      #expect(presses == [true, false, true, false])
    }
    #expect(presentations.isEmpty)
    coordinator.routePickerViewWillBeginPresentingRoutes(view)
    coordinator.routePickerViewDidEndPresentingRoutes(view)
    #expect(presentations == [true, false])
  }
#endif

@Test @MainActor func timelineCommitsOnlyOncePerGesture() async {
  var scrub = PlayerScrub()
  let client = PlaybackClient(address: "http://127.0.0.1:1")
  let info = SessionInfo.with { $0.url = "/play/test/video" }
  let initial = scrub.edit(false, current: 34)
  #expect(initial == nil)
  for second in [82.5, 0, 120, 13] {
    scrub.move(to: second)
    let snapshot = scrub
    let preview = Task { await snapshot.previewURL(client: client, info: info) }
    preview.cancel()
    #expect(await preview.value == nil)
    let destination = scrub.edit(false, current: 34)
    let repeated = scrub.edit(false, current: 35)
    #expect(destination == second && repeated == nil)
    #expect(!scrub.dragging && scrub.preview == nil)
  }
}
