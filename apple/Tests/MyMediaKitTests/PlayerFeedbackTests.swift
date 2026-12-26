#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaKit
  @testable import MyMediaUI

  @Test @MainActor func playerPointerFollowsResizedControlsAndIgnoresOtherWindows() {
    let player = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 800, height: 500),
      styleMask: [.titled], backing: .buffered, defer: false)
    let library = NSWindow()
    let pointer = PlayerPointer()
    let region = PlayerPointer.Region(frame: NSRect(x: 20, y: 30, width: 34, height: 34))
    player.contentView?.addSubview(region)
    pointer.register(region)
    defer { pointer.remove(region) }
    var changes: [Bool] = []
    var presses = 0
    region.changed = { changes.append($0) }
    region.clicked = { presses += 1 }
    let point = CGPoint(x: 35, y: 45)
    #expect(region.hitTest(point) == nil)
    pointer.update(window: player, point: point, down: false)
    #expect(pointer.isOverControl)
    pointer.update(window: player, point: point, down: true)
    region.setFrameOrigin(CGPoint(x: 220, y: 30))
    pointer.update(window: player, point: point, down: true)
    #expect(!pointer.isOverControl)
    let moved = CGPoint(x: 235, y: 45)
    pointer.update(window: player, point: moved, down: true)
    pointer.update(window: library, point: moved, down: true)
    #expect(changes == [true, false, true, false])
    #expect(presses == 2)
    #expect(!pointer.isOverControl)
  }

  @Test @MainActor func pressedPlayerButtonsRenderContrastingFeedback() throws {
    func center(bright: Bool, pressed: Bool, enabled: Bool) throws -> CGFloat {
      let renderer = ImageRenderer(
        content: (bright ? Color.white : .black)
          .frame(width: 34, height: 34)
          .modifier(PlayerButtonFeedback(pressed: pressed, bright: bright))
          .disabled(!enabled))
      let image = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
      return try #require(image.colorAt(x: 17, y: 17)?.usingColorSpace(.sRGB)).redComponent
    }
    for bright in [false, true] {
      let normal = try center(bright: bright, pressed: false, enabled: true)
      let pressed = try center(bright: bright, pressed: true, enabled: true)
      let disabled = try center(bright: bright, pressed: true, enabled: false)
      #expect(abs(pressed - normal) > 0.1)
      #expect(disabled == normal)
    }
  }

  @Test @MainActor func returnControlDrawsPressedFeedbackInsideItsCapsule() throws {
    let control = MediaReturnButton.Control(frame: NSRect(x: 0, y: 0, width: 84, height: 40))
    let bitmap = try #require(
      NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 84, pixelsHigh: 40, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
      ))
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    control.draw(control.bounds)
    #expect(bitmap.colorAt(x: 42, y: 20)?.alphaComponent == 0)
    control.highlight(true)
    control.draw(control.bounds)
    let center = try #require(bitmap.colorAt(x: 42, y: 20))
    #expect(center.alphaComponent > 0.2)
    #expect(bitmap.colorAt(x: 0, y: 0)?.alphaComponent == 0)
  }
#endif
