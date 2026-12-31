import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit
@testable import MyMediaUI

#if os(macOS)
  import AppKit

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

@Test @MainActor func phoneCanvasKeepsPictureAlignedWithSystemOrientation() throws {
  for viewport in [CGSize(width: 390, height: 844), CGSize(width: 844, height: 390)] {
    let lift = CaptionAppearance.phoneTransportLift(height: viewport.height, footer: 120)
    let baseline = viewport.height - CaptionAppearance.phoneClearance(footer: 120)
    #expect(viewport.height / 2 - lift + 64 <= baseline)
    let content = PhonePlaybackCanvas {
      HStack(spacing: 0) {
        Color.white
        Color.black
      }
    }.frame(width: viewport.width, height: viewport.height)
    // Read the owned bitmap directly. Cropping a lazy CGImage can time out waiting
    // for the simulator's image provider before the first pixel is available.
    let width = Int(viewport.width)
    let height = Int(viewport.height)
    let context = try #require(
      CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
          | CGBitmapInfo.byteOrder32Big.rawValue))
    var renderedSize = CGSize.zero
    ImageRenderer(content: content).render { size, draw in
      renderedSize = size
      draw(context)
    }
    #expect(renderedSize == viewport)
    let pixels = try #require(context.data).assumingMemoryBound(to: UInt8.self)
    for column in [10, width - 10] {
      for row in [10, height - 10] {
        let rgba = pixels.advanced(by: row * context.bytesPerRow + column * 4)
        let white = column == 10
        #expect(rgba[3] == 255)
        #expect(rgba[0] == (white ? 255 : 0))
      }
    }
  }
}

@MainActor
struct PlaybackLayoutTests {
  private let client = PlaybackClient(address: "file:///entry-tests")

  @Test func homeEditorHidesBeforeHeadingsReachItAndReturnsAtTop() {
    for inset: CGFloat in [0, 62, 106] {
      #expect(ShelfHome.showsEditButton(offset: -inset, topInset: inset))
      #expect(!ShelfHome.showsEditButton(offset: 44 - inset, topInset: inset))
      #expect(!ShelfHome.showsEditButton(offset: 800, topInset: inset))
      #expect(ShelfHome.showsEditButton(offset: -inset - 20, topInset: inset))
    }
  }

  @Test func darkQueueMaintainsContrastWithSelectedRow() {
    for current in [true, false] {
      let color = PlaybackQueueView.rowInk(current: current).resolve(in: EnvironmentValues())
      let luminance =
        0.2126 * Double(color.linearRed) + 0.7152 * Double(color.linearGreen)
        + 0.0722 * Double(color.linearBlue)
      // White row highlight over the dark player surface.
      let alpha = current ? 0.14 : 0.04
      let gray = 0.095 * (1 - alpha) + alpha
      let background = pow((gray + 0.055) / 1.055, 2.4)
      #expect((luminance + 0.05) / (background + 0.05) >= 4.5)
    }
  }

  #if os(iOS)
    @Test func searchFieldReservesSpaceAboveResults() throws {
      for width: CGFloat in [320, 420] {
        let home = MediaHome(address: client.address)
        let view = home.phoneSearch { Color.red.frame(height: 160) }.frame(width: width)
        let image = try #require(ImageRenderer(content: view).cgImage)
        #expect(image.width == Int(width))
        #expect(image.height >= 160 + 44)
      }
    }

    @Test func longTitlesAndCastUseMoreRoomAtLargeSizes() throws {
      let title = DetailTitle(title: String(repeating: "暮色山海与远方的灯塔", count: 5))
      let normal = try #require(ImageRenderer(content: title.frame(width: 280)).cgImage)
      let large = try #require(
        ImageRenderer(content: title.frame(width: 280).dynamicTypeSize(.xxxLarge)).cgImage)
      #expect(normal.height > 80)
      #expect(large.height > normal.height)
      let person = try Favorite(
        jsonUTF8Bytes: Data(#"{"kind":"person","name":"Alexandra Grey"}"#.utf8))
      let card = CastCard(client: client, person: person, role: "配音 · 海边的旅人", liked: false)
      let portrait = try #require(ImageRenderer(content: card).cgImage)
      let expanded = try #require(ImageRenderer(content: card.dynamicTypeSize(.xxxLarge)).cgImage)
      #expect(portrait.width >= 108)
      #expect(expanded.width > portrait.width)
      #expect(expanded.height > portrait.height)
    }
  #endif

  #if os(macOS)
    @Test func desktopDetailTitlesGrowBeyondThreeLines() throws {
      let text = String(repeating: "穿过暮色山海与远方的灯塔，", count: 6)
      let title = DetailTitle(title: text)
      let episode = DesktopEpisodeTitle(title: text)
      for width: CGFloat in [280, 360] {
        let work = try #require(ImageRenderer(content: title.frame(width: width)).nsImage)
        let row = try #require(ImageRenderer(content: episode.frame(width: width)).nsImage)
        #expect(work.size.height > 5 * 24)
        #expect(row.size.height > 3 * 24)
      }
    }

    @Test func desktopCastReservesSpaceBeforeLongCreditsScrollIntoView() throws {
      func size(_ name: String, _ role: String) throws -> CGSize {
        var person = Favorite()
        person.name = name
        let card = CastCard(client: client, person: person, role: role, liked: false)
        return try #require(ImageRenderer(content: card).nsImage).size
      }
      let first = try size("张明", "演员")
      let next = try size("Alexandra Elizabeth Montenegro", "配音 · 海边的旅人和远方的灯塔守望者")
      #expect(first.width == next.width)
      #expect(abs(first.height - next.height) <= 1)
      #expect(first.height >= 102 + 4 * 14)
      #expect(first.width >= 140)
      #expect(try size("张明", "").height < first.height)
    }
  #endif
}
