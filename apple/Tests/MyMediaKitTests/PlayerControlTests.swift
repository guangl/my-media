import AVFoundation
import Foundation
import Testing

@testable import MediaPlayerCore
@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import MyMediaUI
  import SwiftUI

  @Test @MainActor func galleryRendersBothAppearances() async throws {
    for scheme in [ColorScheme.light, .dark] {
      let file = ProcessInfo.processInfo.environment["MYMEDIA_GALLERY_PROOF"].map {
        $0 + (scheme == .dark ? "/gallery-dark.png" : "/gallery-light.png")
      }
      try await render(
        ComponentGallery().environment(\.colorScheme, scheme).frame(width: 620, height: 790),
        snapshot: file)
    }
  }

  @Test func phoneCaptionsClearHomeIndicatorAndVisibleFooter() {
    #expect(CaptionAppearance.phoneClearance(footer: 0) == 12)
    #expect(CaptionAppearance.phoneClearance(footer: 44) == 56)
    #expect(CaptionAppearance.phoneClearance(footer: 120) == 132)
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

  @Test @MainActor func phoneTimelineKeepsPlayheadAboveMarksAndBuffer() throws {
    let model = PlayerModel(client: PlaybackClient(address: "file:///test"), downloads: nil)
    model.info = .with { $0.duration = 1419 }
    model.current = 105
    model.buffer = 500
    model.skips.plan = EpisodeSkips(
      revision: 1, duration: 1419,
      segments: [
        .init(kind: "op", start: 0, end: 90, action: "off"),
        .init(kind: "ed", start: 1234, end: 1316, action: "manual"),
      ])
    func track(_ seconds: CGFloat, dragging: Bool = false) throws -> NSBitmapImageRep {
      let renderer = ImageRenderer(
        content: PhoneTimelineTrack(progress: 600 * seconds / 1419, dragging: dragging) {
          TimelineMarks(model: model)
        }.frame(width: 600, height: 20))
      renderer.scale = 4
      return NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
    }
    let playing = try track(105)
    let dragging = try track(1280, dragging: true)
    // A disabled opening stays white. Played, buffered and unbuffered are distinct.
    let played = try #require(playing.colorAt(x: 60, y: 40))
    let buffered = try #require(playing.colorAt(x: 500, y: 40))
    let unbuffered = try #require(playing.colorAt(x: 1500, y: 40))
    #expect(played.blueComponent > 0.95 && played.alphaComponent > 0.95)
    #expect(buffered.alphaComponent < 0.6 && buffered.alphaComponent > unbuffered.alphaComponent)
    #expect(try #require(playing.colorAt(x: 177, y: 24)).alphaComponent > 0.95)
    #expect(try #require(playing.colorAt(x: 2165, y: 40)).blueComponent < 0.5)
    #expect(try #require(dragging.colorAt(x: 2165, y: 40)).blueComponent > 0.95)
    #expect(try #require(dragging.colorAt(x: 2165, y: 16)).alphaComponent > 0.95)
    for (seconds, column) in [(0.0, 2), (4.0, 7), (1419.0, 2397)] {
      let image = try track(seconds)
      #expect(try #require(image.colorAt(x: column, y: 24)).alphaComponent > 0.95)
    }
  }

  @Test @MainActor func openPlaybackMenuPreventsIdleDismissal() {
    #expect(!PlayerScreen.shouldHideControls(idle: 30, interacting: true, paused: false))
    #expect(!PlayerScreen.shouldHideControls(idle: 1, interacting: false, paused: false))
    #expect(PlayerScreen.shouldHideControls(idle: 6, interacting: false, paused: false))
  }

  @Test @MainActor func skipActionsMatchReturnButtonHeight() async throws {
    let client = PlaybackClient(address: "file:///offline")
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    let clip = Clip.with { $0.title = "穿越星海的旅行者" }
    let screen = PlayerScreen(client: client, clip: clip, episodes: [], mode: "auto", model: model)
    for kind in ["op", "ed", "recap", "preview", "undo", "jump"] {
      model.skips.plan = EpisodeSkips(
        revision: 1, duration: 60,
        segments: [.init(kind: kind, start: 0, end: 20, action: "manual")])
      model.undoPosition = ["undo", "jump"].contains(kind) ? 0 : nil
      model.jumpOrigin = kind == "jump" ? 0 : nil
      let host = NSHostingView(rootView: screen.skipAction)
      #expect(host.fittingSize.height == 40)
      #expect(host.fittingSize.width >= 84)
      if let path = ProcessInfo.processInfo.environment["MYMEDIA_SKIP_PROOF"] {
        try await render(
          screen.playbackSurface.frame(width: 560, height: 360),
          snapshot: path + "/" + kind + ".png")
      }
    }
  }

  @MainActor func checkPlayerReturnButton(_ window: NSWindow) throws -> MediaReturnButton.Control {
    func returnControl(_ view: NSView) -> MediaReturnButton.Control? {
      if let button = view as? MediaReturnButton.Control { return button }
      for child in view.subviews {
        if let button = returnControl(child) { return button }
      }
      return nil
    }
    let content = try #require(window.contentView)
    let button = try #require(returnControl(content))
    let rect = button.convert(button.bounds, to: nil)
    #expect(abs(rect.minX - window.contentLayoutRect.minX - 16) < 1)
    #expect(abs(window.contentLayoutRect.maxY - rect.maxY - 16) < 1)
    #expect(rect.width >= 84 && rect.height >= 40)
    let root = try #require(content.superview)
    // Hit-test from the window frame so title bar overlap fails the test too.
    for horizontal in [rect.minX + 12, rect.midX, rect.maxX - 12] {
      for vertical in [rect.minY + 8, rect.midY, rect.maxY - 8] {
        let hit = root.hitTest(NSPoint(x: horizontal, y: vertical))
        let matched = hit === button
        try #require(
          matched, "Unexpected hit at \(horizontal), \(vertical): \(String(describing: hit))")
      }
    }
    return button
  }

  @Test func volumeRowFitsDrawerAndCentersSystemVolume() {
    for width in stride(from: CGFloat(100), through: 320, by: 4) {
      let layout = PhoneHeaderLayout(width: width)
      let slider = layout.sliderWidth >= 44 ? layout.sliderWidth : 0
      #expect(88 + slider + (layout.showsPercent ? 56 : 0) <= width)
    }
    #expect(PhoneHeaderLayout(width: 276).sliderWidth == 108)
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

private final class FailedMediaItem: AVPlayerItem, @unchecked Sendable {
  override var status: AVPlayerItem.Status { .failed }
}

@Test @MainActor func failedDirectBufferBypassesCacheBeforeReportingNativeError() throws {
  let client = PlaybackClient(address: "http://127.0.0.1:1")
  let model = PlayerModel(client: client, downloads: nil)
  defer { model.close() }
  let origin = try #require(URL(string: "http://127.0.0.1:1/play/video.mp4"))
  let item = FailedMediaItem(url: origin)
  model.info = SessionInfo.with {
    $0.url = "/play/video.mp4"
    $0.mode = "direct"
    $0.duration = 120
    $0.playbackCacheMode = "memory"
    $0.playbackCacheMib = 32
  }
  model.directBuffer = DirectBuffer(
    origin: origin, duration: 120, capacity: 32 << 20, mode: "memory")
  #expect(model.handlePlaybackFailure(item))
  #expect(model.bypassDirectBuffer)
  #expect(model.directBuffer == nil)
  #expect(model.error.isEmpty)
  #expect((model.native.currentItem?.asset as? AVURLAsset)?.url == origin)
  #expect(model.handlePlaybackFailure(item))
  #expect(!model.error.isEmpty)
}

@Test @MainActor func failedSegmentBufferReturnsToOriginalPlaylist() throws {
  let client = PlaybackClient(address: "http://127.0.0.1:1")
  let model = PlayerModel(client: client, downloads: nil)
  defer { model.close() }
  let origin = try #require(URL(string: "http://127.0.0.1:1/play/master.m3u8"))
  model.info = SessionInfo.with {
    $0.url = "/play/master.m3u8"
    $0.mode = "remux"
    $0.duration = 120
  }
  model.hlsBuffer = try HLSBuffer(
    origin: origin, capacity: 1024, playlist: Data("#EXTM3U\n#EXTINF:4.0,\n0.m4s\n".utf8))
  #expect(model.handlePlaybackFailure(FailedMediaItem(url: origin)))
  #expect(model.hlsBuffer == nil)
  #expect(!model.bypassDirectBuffer)
  #expect(model.error.isEmpty)
  #expect((model.native.currentItem?.asset as? AVURLAsset)?.url == origin)
}

private final class BufferedMediaItem: AVPlayerItem, @unchecked Sendable {
  override var loadedTimeRanges: [NSValue] {
    [NSValue(timeRange: CMTimeRange(start: .zero, end: CMTime(value: 30, timescale: 1)))]
  }
  override func currentTime() -> CMTime { CMTime(value: 12, timescale: 1) }
}

@Test @MainActor func nativeBufferReportsOnlyTheRemainingRangeAfterSeek() throws {
  let model = PlayerModel(client: PlaybackClient(address: "http://127.0.0.1:1"), downloads: nil)
  defer { model.close() }
  let item = BufferedMediaItem(url: URL(fileURLWithPath: "/unused"))
  model.updateNative(item, time: 12, now: .now)
  #expect(model.buffer == 18)
  model.updateNative(item, time: 31, now: .now)
  #expect(model.buffer == 0)
}

@Test func wideColorCroppingPreservesHorizontalAndVerticalSafetyMargins() throws {
  let width = 128
  let height = 96
  var data = Data(repeating: 0, count: width * height * 8)
  for row in 12..<(height - 12) {
    for column in 8..<(width - 8) {
      data[(row * width + column) * 8 + 5] = 255
    }
  }
  let bars = try #require(BlackBars.measure(data, width: width, height: height, wide: true))
  #expect(bars == BlackBars(horizontal: 6, vertical: 10))
  let context = try #require(
    CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
  )
  let image = try #require(context.makeImage())
  let cropped = bars.crop(image)
  #expect(cropped.width == 116 && cropped.height == 76)
  #expect(BlackBars().crop(image) === image)
}

#if os(macOS)
  @Test @MainActor func watchedSeasonTransitionLeavesSpecialsSelectable() throws {
    var first = Clip()
    first.playable = true
    first.series = "海岸"
    first.title = first.series
    first.episode = "12"
    first.season = "1"
    first.id = "s1"
    first.progress.watched = true
    var special = first
    special.id = "extra"
    special.season = "0"
    special.episode = "1"
    var next = special
    next.id = "s2"
    next.season = "2"
    let rows = [first, special, next]
    let client = PlaybackClient(address: "file:///test")
    let screen = PlayerScreen(client: client, clip: first, episodes: rows, mode: "auto")
    #expect(screen.neighbor(1) == special)
    #expect(screen.completionAction(mode: "next") == .next(next))
    let list = PlayerScreen(
      client: client, clip: first, episodes: rows, mode: "auto", playlistID: "manual")
    #expect(list.completionAction(mode: "next") == .next(special))
    #expect(PlayerScreen.shouldHideControls(idle: 3, interacting: false, paused: false))
    #expect(!PlayerScreen.shouldHideControls(idle: 3, interacting: true, paused: false))
    #expect(!PlayerScreen.shouldHideControls(idle: 3, interacting: false, paused: true))
  }

  @Test @MainActor func playbackEndAndQueueRenderInNativeWindow() async throws {
    let client = PlaybackClient(address: "file:///test")
    var first = Clip()
    first.id = "first"
    first.title = "海岸"
    first.series = first.title
    first.season = "1"
    first.episode = "1"
    first.playable = true
    var next = first
    next.id = "next"
    next.episode = "2"
    next.progress.watched = true
    let model = PlayerModel(client: client, downloads: nil)
    model.info = .with { $0.duration = 1200 }
    model.current = 1200
    model.finishPlayback()
    let screen = PlayerScreen(
      client: client, clip: first, episodes: [first, next], mode: "auto", model: model)
    let path = ProcessInfo.processInfo.environment["MYMEDIA_END_PREVIEW"]
    try await render(screen, snapshot: path)
    try await render(
      PlaybackQueueView(client: client, rows: [first, next], current: first.id) { _ in }.frame(
        width: 380
      ).frame(maxWidth: .infinity, alignment: .trailing).background(.black),
      snapshot: path.map { $0 + ".queue.png" })
    try await render(screen.keyGuide)
    model.close()
  }
#endif

#if os(macOS)
  @Test @MainActor func desktopClicksAndShortcutsStayOnCurrentItem() throws {
    let client = PlaybackClient(address: "file:///test")
    let model = PlayerModel(client: client, downloads: nil)
    model.info = .with {
      $0.duration = 200
      $0.chapters = [.with { $0.seconds = 10 }, .with { $0.seconds = 60 }]
      $0.sidecars = ["example.srt"]
    }
    defer { model.close() }
    model.current = 30
    var fullScreenToggles = 0
    let gestures = PlaybackGestures(
      model: model, locked: false, seconds: 10, volume: .constant(1),
      dimming: .constant(0), visible: .constant(true), interaction: .constant(.now),
      fullscreenAction: { fullScreenToggles += 1 })
    gestures.doubleTap(at: 12, width: 600)
    gestures.doubleTap(at: 580, width: 600)
    #expect(fullScreenToggles == 2 && model.paused && model.current == 30)
    let screen = PlayerScreen(
      client: client, clip: Clip(), episodes: [], mode: "auto", model: model)
    func press(_ key: String, code: UInt16, flags: NSEvent.ModifierFlags = []) throws -> Bool {
      let event = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero,
          modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil, characters: key,
          charactersIgnoringModifiers: key, isARepeat: false, keyCode: code))
      return screen.handleKey(event)
    }
    let forward = try press("", code: 124, flags: .command)
    #expect(forward && model.current == 60)
    let back = try press("", code: 123, flags: .command)
    #expect(back && model.current == 10)
    let half = try press("5", code: 23)
    #expect(half && model.current == 100)
    let faster = try press("]", code: 30)
    #expect(faster && model.speed == 1.25)
    let reset = try press("\\", code: 42)
    #expect(reset && model.speed == 1)
    let unrelated = try press("5", code: 23, flags: .option)
    #expect(!unrelated)
  }

  @Test @MainActor func rewindCaptionsRestoreAfterPlaybackWithoutChangingTrackPreference() {
    let model = PlayerModel(client: PlaybackClient(address: "file:///test"), downloads: nil)
    defer { model.close() }
    model.info = .with {
      $0.duration = 180
      $0.sidecars = ["sample.chs.srt"]
    }
    model.subtitle = "no"
    model.current = 30
    model.jumpTo(20)
    #expect(model.subtitle != "no")
    model.current = 29
    model.restoreRewindCaption()
    #expect(model.subtitle != "no")
    model.current = 30
    model.restoreRewindCaption()
    #expect(model.subtitle == "no" && model.restoreCaptionAt == nil)
    model.jumpTo(20)
    model.finishPlayback()
    #expect(model.subtitle == "no" && model.restoreCaptionAt == nil)
  }
#endif
