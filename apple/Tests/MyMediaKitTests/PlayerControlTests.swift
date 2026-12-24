import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import SwiftUI

  @Test func phonePlaybackKeepsLandscapeCanvasUnderPortraitLockAndAfterUnlock() {
    let portrait = CGSize(width: 420, height: 912)
    let landscape = CGSize(width: 912, height: 420)
    for window in [portrait, portrait, landscape, portrait, landscape] {
      let layout = PhonePlaybackLayout(window: window)
      #expect(layout.canvas == landscape)
      #expect(layout.rotated == (window == portrait))
    }
    #expect(!PhonePlaybackLayout(window: .zero).rotated)
  }

  @Test func routeControlReleasesWhenTouchLeavesOrEnds() {
    let bounds = CGRect(x: 0, y: 0, width: 44, height: 44)
    let center = CGPoint(x: 22, y: 22)
    #expect(routeControlPressed(active: true, location: center, bounds: bounds))
    #expect(!routeControlPressed(active: true, location: CGPoint(x: 45, y: 22), bounds: bounds))
    #expect(!routeControlPressed(active: false, location: center, bounds: bounds))
  }

  @Test @MainActor func phoneButtonFeedbackKeepsItsFullTargetWhenPressed() throws {
    for size: CGFloat in [44, 48, 64] {
      func sample(pressed: Bool, enabled: Bool) throws -> CGFloat {
        let renderer = ImageRenderer(
          content: Color.clear.frame(width: 12, height: 12)
            .modifier(PhonePressFeedback(pressed: pressed, size: size))
            .disabled(!enabled))
        let image = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
        #expect(image.size == CGSize(width: size, height: size))
        return try #require(image.colorAt(x: Int(size / 2), y: 6)).alphaComponent
      }
      #expect(try sample(pressed: false, enabled: true) == 0)
      #expect(try sample(pressed: true, enabled: true) > 0.2)
      #expect(try sample(pressed: true, enabled: false) == 0)
    }
  }

  @Test func phonePressRemainsActiveUntilEveryControlIsReleased() {
    var pressed = PhoneControlPressed.defaultValue
    PhoneControlPressed.reduce(value: &pressed) { true }
    PhoneControlPressed.reduce(value: &pressed) { false }
    #expect(pressed)
  }

  @Test @MainActor func phoneTimelineClipsShortProgressWithoutClippingTheThumb() throws {
    func track(_ seconds: CGFloat, dragging: Bool = false) throws -> NSBitmapImageRep {
      let renderer = ImageRenderer(
        content: PhoneTimelineTrack(progress: 600 * seconds / 1419, dragging: dragging)
          .frame(width: 600, height: 20))
      renderer.scale = 4
      return NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
    }
    let start = try track(0)
    let early = try track(4)
    let end = try track(1419)
    let dragging = try track(4, dragging: true)
    // At 4 seconds the fill is only 1.69 points wide, inside the left cap.
    #expect(try #require(start.colorAt(x: 3, y: 40)).alphaComponent < 0.5)
    #expect(try #require(early.colorAt(x: 3, y: 40)).alphaComponent > 0.95)
    #expect(try #require(early.colorAt(x: 3, y: 29)).alphaComponent < 0.05)
    #expect(try #require(early.colorAt(x: 8, y: 40)).alphaComponent < 0.5)
    #expect(try #require(end.colorAt(x: 2396, y: 40)).alphaComponent > 0.95)
    #expect(try #require(end.colorAt(x: 2396, y: 29)).alphaComponent < 0.05)
    #expect(try #require(dragging.colorAt(x: 6, y: 16)).alphaComponent > 0.95)
  }

  @Test @MainActor func openPlaybackMenuPreventsIdleDismissal() {
    #expect(!PlayerScreen.shouldHideControls(idle: 30, interacting: true, paused: false))
    #expect(!PlayerScreen.shouldHideControls(idle: 1, interacting: false, paused: false))
    #expect(PlayerScreen.shouldHideControls(idle: 6, interacting: false, paused: false))
  }

  @Test func phoneHeaderReservesBothSidesOfTheClockAndCentersSystemVolume() {
    for width: CGFloat in [468, 550, 696, 752] {
      let layout = PhoneHeaderLayout(width: width)
      let volumeWidth = layout.sliderWidth + 44 + (layout.showsPercent ? 56 : 0)
      #expect(layout.showsClock)
      #expect(max(140, volumeWidth) + 8 <= width / 2 - 64)
    }
    #expect(!PhoneHeaderLayout(width: 294).showsClock)
    #expect(!PhoneHeaderLayout(width: 468).showsPercent)
    #expect(PhoneHeaderLayout(width: 752).sliderWidth == 108)
    let bounds = CGRect(x: 0, y: 0, width: 108, height: 44)
    for origin: CGFloat in [0, 7, 14] {
      let track = CGRect(x: 2, y: origin, width: 104, height: 18)
      let centered = PhoneHeaderLayout.centeredTrack(track, in: bounds)
      #expect(centered.midY == bounds.midY)
      #expect(centered.minX == track.minX && centered.size == track.size)
    }
  }

  @Test func barPlacementRetainsRelativePositionAndClampsToWindow() {
    let bar = CGSize(width: 640, height: 84)
    let bounds = ControlBarPlacement(canvas: CGSize(width: 960, height: 484), bar: bar)
    let bottom = CGPoint(x: 0.5, y: 1)
    #expect(bounds.position(anchor: bottom, translation: .zero) == CGPoint(x: 160, y: 400))
    let middle = bounds.anchor(after: CGSize(width: 80, height: -200), from: bottom)
    #expect(middle == CGPoint(x: 0.75, y: 0.5))
    let smaller = ControlBarPlacement(canvas: CGSize(width: 640, height: 284), bar: bar)
    #expect(smaller.position(anchor: middle, translation: .zero) == CGPoint(x: 0, y: 100))
    #expect(
      smaller.anchor(after: CGSize(width: 90, height: -500), from: middle) == CGPoint(x: 0.75, y: 0)
    )
    #expect(
      bounds.anchor(after: CGSize(width: -800, height: 900), from: middle) == CGPoint(x: 0, y: 1))
  }
#endif
