import AVFoundation
import SwiftUI
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import MyMediaUI
#endif

#if os(iOS)
  import UIKit
#endif

@Test @MainActor func holdingAtDoubleSpeedRestoresTheOriginalRateOnRelease() async {
  let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  model.info = SessionInfo()
  model.paused = false
  model.setRate(2)
  let gesture = PlaybackGestures(
    model: model, locked: false, seconds: 15, volume: .constant(1),
    dimming: .constant(0), visible: .constant(false), interaction: .constant(.distantPast))
  await gesture.updateHold(true)
  #expect(model.temporary && model.effectiveRate == 3 && model.speed == 2)
  #expect(model.native.rate == 3)
  await gesture.updateHold(false)
  #expect(!model.temporary && model.effectiveRate == 2 && model.boostRate == nil)
  #expect(model.native.rate == 2)
}

#if os(iOS)
  @Test @MainActor func landscapePlayerListsScrollToTheLastOption() async throws {
    func scrollView(_ view: UIView) -> UIScrollView? {
      if let scroll = view as? UIScrollView { return scroll }
      for child in view.subviews {
        if let scroll = scrollView(child) { return scroll }
      }
      return nil
    }
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    let screen = PlayerScreen(
      client: client, clip: Clip(), episodes: [], mode: "auto", model: model)
    let episodes = try (1...16).map { index in
      try Clip(jsonUTF8Bytes: Data(#"{"id":"\#(index)","episode":"\#(index)"}"#.utf8))
    }
    let queue = screen.episodeOptions(episodes)
    let panels = [
      (AnyView(screen.optionsDrawer(.timer)), 14),
      (AnyView(screen.optionsDrawer(.speed)), PlaybackRateChoices.rates.count),
      (AnyView(queue), episodes.count),
    ]
    for (panel, count) in panels {
      let host = UIHostingController(rootView: panel)
      let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 640, height: 320))
      window.rootViewController = host
      window.isHidden = false
      defer { window.isHidden = true }
      window.layoutIfNeeded()
      host.view.layoutIfNeeded()
      try await Task.sleep(for: .milliseconds(100))
      host.view.layoutIfNeeded()
      let scroll = try #require(scrollView(host.view))
      #expect(scroll.isScrollEnabled && scroll.panGestureRecognizer.isEnabled)
      let end = scroll.contentSize.height - scroll.bounds.height
      #expect(end > 0)
      #expect(scroll.contentSize.height >= CGFloat(count * 44))
      #expect(scroll.bounds.width == 276)
      if count == 14 { #expect(abs(scroll.contentOffset.y - end) < 1) }
      scroll.setContentOffset(CGPoint(x: 0, y: end), animated: false)
      #expect(abs(scroll.contentOffset.y - end) < 1)
      scroll.setContentOffset(.zero, animated: false)
      #expect(scroll.contentOffset.y == 0)
    }
  }

#endif

@Test @MainActor func timelineCommitsOnlyOncePerGesture() async throws {
  var scrub = PlayerScrub()
  let client = PlaybackClient(address: "http://127.0.0.1:1")
  let info = try SessionInfo(jsonUTF8Bytes: Data(#"{"url":"/play/test/video"}"#.utf8))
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

@Test func longPressUsesMovementOnlyAndAlwaysAccelerates() {
  #expect(PlaybackDrag.canHold(translation: .zero))
  #expect(PlaybackDrag.canHold(translation: CGSize(width: -4, height: 5)))
  #expect(!PlaybackDrag.canHold(translation: CGSize(width: 12, height: 0)))
  #expect(PlaybackDrag.holdSpeed(current: 1, preferred: 1.5) == 1.5)
  #expect(PlaybackDrag.holdSpeed(current: 1.5, preferred: 0) == 2)
  #expect(PlaybackDrag.holdSpeed(current: 2, preferred: 2) == 3)
}

@Test func phoneTimelineNeverStartsTheSwipeToDismissGesture() {
  for size in [CGSize(width: 390, height: 844), CGSize(width: 844, height: 390)] {
    let center = size.width / 2
    for inset in [0.0, 18, 22, 44] {
      #expect(!PlaybackDrag.canDismiss(from: CGPoint(x: center, y: size.height - inset), in: size))
    }
    #expect(PlaybackDrag.canDismiss(from: CGPoint(x: center, y: size.height / 2), in: size))
    #expect(!PlaybackDrag.canDismiss(from: CGPoint(x: 30, y: size.height / 2), in: size))
  }
}

@Test func timelineCommitsLiftPositionAfterFastForwardAndReverseDrags() {
  var scrub = PlayerScrub()
  for (last, lift, expected) in [
    (200.0, 300.0, 710.0), (450, 150, 355), (10, -5, 0), (590, 610, 1420),
  ] {
    scrub.move(to: PlayerScrub.seconds(at: last, width: 600, duration: 1420))
    let committed = scrub.release(at: lift, width: 600, duration: 1420)
    #expect(committed == expected)
    let duplicate = scrub.release(at: last, width: 600, duration: 1420)
    #expect(duplicate == nil)
    #expect(!scrub.dragging)
  }
}

@Test @MainActor func doubleTapAnywhereTogglesPlaybackWithoutSeeking() throws {
  let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  model.info = try SessionInfo(jsonUTF8Bytes: Data(#"{"duration":120}"#.utf8))
  model.current = 42
  model.paused = false
  func tap(_ position: CGFloat, locked: Bool = false) {
    PlaybackGestures(
      model: model, locked: locked, seconds: 15, backward: 5, volume: .constant(1),
      dimming: .constant(0), visible: .constant(false), interaction: .constant(.distantPast)
    ).doubleTap(at: position, width: 900)
  }
  tap(450, locked: true)
  #expect(!model.paused && model.current == 42)
  tap(450)
  #expect(model.paused && model.current == 42)
  tap(520)
  #if os(iOS)
    // The unhosted Catalyst runner can report protected data unavailable.
    // A resume gesture must honor the same lock as the transport button.
    #expect(model.paused == !UIApplication.shared.isProtectedDataAvailable)
  #else
    #expect(!model.paused)
  #endif
  #expect(model.current == 42)
  tap(120)
  #expect(model.current == 42 && model.paused)
  tap(780)
  #expect(model.current == 42)
  #if os(iOS)
    #expect(model.paused == !UIApplication.shared.isProtectedDataAvailable)
  #else
    #expect(!model.paused)
  #endif
  var button = PhoneTransportTap()
  let now = ContinuousClock.now
  let first = button.accept(at: now)
  let second = button.accept(at: now + .milliseconds(140))
  let third = button.accept(at: now + .milliseconds(500))
  #expect(first && !second && third)
}

#if os(macOS)
  @Test @MainActor func playerQueueShowsNumbersAndKeepsUnnumberedTitles() {
    var row = Clip()
    row.title = "特别篇"
    #expect(PlaybackQueueView.rowTitle(row) == "特别篇")
    row.episode = "12"
    #expect(PlaybackQueueView.rowTitle(row) == "第 12 集")
    row.fields = [
      .with {
        $0.key = "episodeTitle"
        $0.value = " 返航 "
      }
    ]
    #expect(PlaybackQueueView.rowTitle(row) == "第 12 集 · 返航")
  }

  @Test func playerQueueFillsSixEpisodeTailAndStopsAtSeasonBoundary() {
    let rows = (1...18).map { number in
      var row = Clip()
      row.id = String(number)
      row.episode = row.id
      row.season = "1"
      return row
    }
    var window = EpisodeWindow()
    window.seasons = [
      .with {
        $0.season = "1"
        $0.firstID = rows[0].id
        $0.count = 18
      }
    ]
    window.previous = "start:" + rows[0].id
    window.following = "start:next-season"
    var loaded = Array(rows.suffix(6))
    let previous = window.nextSeasonPage(for: "1", rows: loaded)
    #expect(previous == window.previous)
    var page = EpisodeWindow.Page()
    page.items = Array(rows.prefix(12))
    window.extend(page, at: previous, rows: &loaded)
    #expect(loaded == rows)
    #expect(window.nextSeasonPage(for: "1", rows: loaded).isEmpty)
    #expect(window.nextSeasonPage(for: "1", rows: page.items) == window.following)
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_HOLD_VIDEO"] != nil))
  @MainActor func mouseHoldChangesNativePlaybackAndReleases() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_HOLD_VIDEO"])
    let client = PlaybackClient(address: "file:///invalid")
    let model = PlayerModel(client: client, downloads: nil)
    model.info = SessionInfo.with { $0.duration = 24 }
    let screen = PlayerScreen(
      client: client, clip: Clip(), episodes: [], mode: "auto", model: model)
    let host = NSHostingView(rootView: screen.playbackSurface.frame(width: 900, height: 500))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 900, height: 500), styleMask: .borderless,
      backing: .buffered, defer: false)
    window.contentView = host
    window.orderBack(nil)
    defer {
      window.orderOut(nil)
      window.contentView = nil
      model.close()
    }
    model.native.replaceCurrentItem(with: AVPlayerItem(url: URL(fileURLWithPath: path)))
    model.paused = false
    model.setRate(2)
    for _ in 0..<100 where model.native.currentTime().seconds < 0.1 {
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(model.native.rate == 2 && model.native.currentTime().seconds > 0)
    for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
      let event = try #require(
        NSEvent.mouseEvent(
          with: type, location: CGPoint(x: 200, y: 220), modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
      window.sendEvent(event)
      try await Task.sleep(for: .milliseconds(600))
      let rate: Float = type == .leftMouseDown ? 3 : 2
      #expect(model.native.rate == rate)
      #expect(model.speed == 2 && !model.paused)
      let start = model.native.currentTime().seconds
      let clock = ProcessInfo.processInfo.systemUptime
      try await Task.sleep(for: .milliseconds(400))
      let elapsed = ProcessInfo.processInfo.systemUptime - clock
      let measured = (model.native.currentTime().seconds - start) / elapsed
      #expect(abs(measured - Double(rate)) < 0.3)
    }
  }

  @MainActor private func hasReturn(_ view: NSView) -> Bool {
    if view is MediaReturnButton.Control { return true }
    for child in view.subviews where hasReturn(child) { return true }
    return false
  }
  @MainActor private func clickPlayer(_ window: NSWindow, at point: CGPoint, expectingReturn: Bool)
    async throws
  {
    let host = try #require(window.contentView)
    for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
      let event = try #require(
        NSEvent.mouseEvent(
          with: type, location: point, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
      window.sendEvent(event)
    }
    let deadline = ContinuousClock.now + .seconds(3)
    repeat {
      try await Task.sleep(for: .milliseconds(50))
      host.layoutSubtreeIfNeeded()
    } while hasReturn(host) != expectingReturn && ContinuousClock.now < deadline
  }

  @Test @MainActor func desktopTimerOpensDirectlyAndDismissesWithoutPausing() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    model.info = SessionInfo.with { $0.duration = 600 }
    model.reviewAt = 0
    let episodes = (1...3).map { index in
      Clip.with {
        $0.id = "fixture-\(index)"
        $0.episode = String(index)
        $0.season = "1"
        $0.series = "潮汐来信"
        $0.playable = true
      }
    }
    let screen = PlayerScreen(
      client: client, clip: episodes[1], episodes: episodes, mode: "auto", model: model)
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let host = NSHostingView(
      rootView: screen.frame(width: 900, height: 500).defaultAppStorage(defaults))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 900, height: 500), styleMask: .borderless,
      backing: .buffered, defer: false)
    window.contentView = host
    window.orderBack(nil)
    defer {
      window.orderOut(nil)
      window.contentView = nil
    }
    try await Task.sleep(for: .milliseconds(300))
    host.layoutSubtreeIfNeeded()
    try #require(hasReturn(host))
    let paused = model.paused
    try await checkPanelSwitching(window, model: model)
    #expect(model.paused == paused)
  }

  @MainActor private func checkPanelSwitching(_ window: NSWindow, model: PlayerModel) async throws {
    let host = try #require(window.contentView)
    func capture(_ name: String) async throws {
      try await Task.sleep(for: .milliseconds(300))
      guard let folder = ProcessInfo.processInfo.environment["MYMEDIA_PHONE_PANEL_PROOF"] else {
        return
      }
      let image = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
      host.cacheDisplay(in: host.bounds, to: image)
      let data = try #require(image.representation(using: .png, properties: [:]))
      try data.write(to: URL(fileURLWithPath: folder + "/" + name + ".png"))
    }
    try await capture("before")
    for (name, centerX) in [("timer", 691), ("episodes", 609), ("speed", 650)] {
      try await clickPlayer(window, at: CGPoint(x: centerX, y: 46), expectingReturn: false)
      try await capture(name)
      try #require(!hasReturn(host))
    }
    // The fifth speed row is 1.5× above the bar.
    try await clickPlayer(window, at: CGPoint(x: 650, y: 209), expectingReturn: true)
    #expect(model.speed == 1.5)
    try #require(hasReturn(host))
    try await clickPlayer(window, at: CGPoint(x: 609, y: 46), expectingReturn: false)
    try await clickPlayer(window, at: CGPoint(x: 150, y: 220), expectingReturn: true)
    #expect(hasReturn(host))
  }

  @Test @MainActor func phoneDrawersAndNextEpisodeFitLandscape() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    model.info = SessionInfo()
    var first = Clip()
    first.id = "one"
    first.episode = "10"
    first.series = "示例剧集"
    first.playable = true
    var second = first
    second.id = "two"
    second.episode = "11"
    first.fields = [
      .with {
        $0.key = "episodeTitle"
        $0.value = "海雾散去后，远处的灯塔终于亮了起来"
      }
    ]
    second.fields = first.fields
    let screen = PlayerScreen(
      client: client, clip: first, episodes: [first, second],
      mode: "auto", model: model)
    let folder = ProcessInfo.processInfo.environment["MYMEDIA_PHONE_PANEL_PROOF"]
    try await render(
      screen.playbackSurface.frame(width: 920, height: 540).background(.black),
      snapshot: folder.map { $0 + "/desktop.png" })
    for panel in [PhonePanel.timer, .speed] {
      try await render(
        screen.optionsDrawer(panel).frame(width: 844, height: 390).background(.black),
        snapshot: folder.map { $0 + "/\(panel.rawValue).png" })
    }
    try await render(
      screen.nextEpisodePreview(AutoNext(row: second))
        .frame(width: 844, height: 390).background(.black),
      snapshot: folder.map { $0 + "/next.png" })
    try await render(
      screen.episodeOptions([first, second]).frame(width: 844, height: 390).background(.black),
      snapshot: folder.map { $0 + "/queue.png" })
  }
#endif
