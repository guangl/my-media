import AVFoundation
import SwiftUI
import Testing

@testable import MyMediaKit
@testable import MyMediaUI

#if os(iOS)
  import UIKit
#endif

@Test(arguments: ["/play/test/original", "/play/test/index.m3u8", "/play/test/compatible.mp4"])
@MainActor func holdingAtDoubleSpeedRestoresTheOriginalRateOnRelease(_ url: String) async throws {
  let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
  model.info = try SessionInfo(jsonUTF8Bytes: Data(#"{"url":"\#(url)"}"#.utf8))
  let expected: Float = url.hasSuffix(".m3u8") ? 2 : 3
  model.paused = false
  model.setRate(2)
  let gesture = PlaybackGestures(
    model: model, locked: false, seconds: 15, volume: .constant(1),
    dimming: .constant(0), visible: .constant(false), interaction: .constant(.distantPast))
  await gesture.updateHold(true)
  #expect(model.temporary && model.effectiveRate == expected && model.speed == 2)
  #expect(model.native.rate == expected)
  #expect(model.holdLimitedByAudio == (expected == 2))
  #expect(!model.native.isMuted)
  await gesture.updateHold(false)
  #expect(!model.temporary && model.effectiveRate == 2 && model.boostRate == nil)
  #expect(!model.holdLimitedByAudio)
  #expect(model.native.rate == 2)
}

#if os(iOS)
  @Test @MainActor func appearancePreviewsFitInsideTheInsetSettingsRow() throws {
    let picker = MediaAppearancePicker("外观", selection: .constant(.dark)).frame(width: 312)
    let standard = try #require(ImageRenderer(content: picker.dynamicTypeSize(.large)).cgImage)
    let large = try #require(
      ImageRenderer(content: picker.dynamicTypeSize(.accessibility1)).cgImage)
    #expect(standard.width == 312 && large.width == 312)
    // Leave room for the title, previews and labels. Standard text fits one row of cards.
    #expect((95...145).contains(standard.height))
    #expect(large.height >= 180)
  }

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

func numberedEpisode(
  _ season: Int, _ episode: Int, kind: String = "anime", id: String? = nil,
  playable: Bool = true, series: String = "海岸"
) throws -> Clip {
  let key = id ?? "s\(season)e\(episode)"
  let json = """
    {"id":"\(key)","libraryKind":"\(kind)","series":"\(series)",
     "season":"\(season)","episode":"\(episode)","playable":\(playable)}
    """
  return try Clip(jsonUTF8Bytes: Data(json.utf8))
}

@Test @MainActor func transportCrossesAdjacentSeasonsInBothDirections() throws {
  let client = PlaybackClient(address: "file:///test")
  let last = try numberedEpisode(1, 12)
  let first = try numberedEpisode(2, 1)
  let second = try numberedEpisode(2, 2)
  let alternate = try numberedEpisode(1, 12, id: "alternate")
  let rows = [alternate, last, try numberedEpisode(0, 1), first, second]
  let before = PlayerScreen(client: client, clip: last, episodes: rows, mode: "auto")
  #expect(before.step(-1) == nil)
  #expect(before.step(1)?.label == "下一季首集")
  #expect(before.step(1)?.row == first)
  #expect(before.continuousNext == first)
  let after = PlayerScreen(client: client, clip: first, episodes: rows, mode: "auto")
  #expect(after.step(-1)?.label == "上一季末集")
  #expect(after.step(-1)?.row == alternate)
  #expect(after.step(1)?.label == "下一集")
  #expect(after.step(1)?.row == second)
  let end = PlayerScreen(client: client, clip: second, episodes: rows, mode: "auto")
  #expect(end.step(1) == nil)
  #expect(end.step(-1)?.label == "上一集")
}

@Test @MainActor func transportNeverBridgesMissingEpisodesOrUnrelatedWorks() throws {
  let client = PlaybackClient(address: "file:///test")
  let last = try numberedEpisode(1, 11)
  let unavailable = try numberedEpisode(1, 12, playable: false)
  let unrelated = try numberedEpisode(1, 12, series: "远方")
  for rows in try [
    [last, numberedEpisode(1, 13)], [last, numberedEpisode(3, 1)],
    [last, numberedEpisode(2, 2)], [last, unavailable, numberedEpisode(2, 1)],
    [last, unrelated],
  ] {
    let start = PlayerScreen(client: client, clip: last, episodes: rows, mode: "auto")
    let end = PlayerScreen(client: client, clip: rows[rows.count - 1], episodes: rows, mode: "auto")
    #expect(start.step(1) == nil && end.step(-1) == nil)
    #expect(start.continuousNext == nil)
  }
}

@Test @MainActor func transportOnlyShowsMovieStepsInsideACollection() throws {
  let client = PlaybackClient(address: "file:///test")
  let film = try numberedEpisode(1, 1, kind: "movie")
  let other = try numberedEpisode(1, 2, kind: "movie")
  let movies = [film, other]
  let single = PlayerScreen(client: client, clip: film, episodes: movies, mode: "auto")
  #expect(single.step(1) == nil && single.step(-1) == nil && !single.hasQueueChoices)
  let list = PlayerScreen(
    client: client, clip: film, episodes: movies, mode: "auto", playlistID: "custom")
  #expect(list.step(1) == nil && list.continuousNext == other)
  let set = PlayerScreen(
    client: client, clip: film, episodes: movies, mode: "auto", movieSet: true)
  #expect(set.step(1)?.label == "下一部" && set.step(1)?.row == other)
  #expect(set.step(-1) == nil)
  let end = PlayerScreen(
    client: client, clip: other, episodes: movies, mode: "auto", movieSet: true)
  #expect(end.step(-1)?.label == "上一部" && end.step(1) == nil)
}

#if os(iOS)
  func changedControlBounds(from before: CGImage, to after: CGImage) throws -> CGRect {
    let original = try #require(before.dataProvider?.data) as Data
    let changed = try #require(after.dataProvider?.data) as Data
    try #require(before.bitsPerPixel == 32 && after.bitsPerPixel == 32)
    try #require(before.width == after.width && before.height == after.height)
    var bounds = CGRect.null
    // Marked openings also change the timeline at the bottom of the player.
    for row in 0..<(after.height - Int(PlaybackDrag.timelineHeight)) {
      for column in 0..<after.width {
        let old = original[row * before.bytesPerRow + column * 4 + 1]
        let new = changed[row * after.bytesPerRow + column * 4 + 1]
        if abs(Int(old) - Int(new)) > 15 {
          bounds = bounds.union(CGRect(x: column, y: row, width: 1, height: 1))
        }
      }
    }
    return bounds
  }

  @Test @MainActor func landscapePlaybackControlsShowProgressAndSeasonSteps() throws {
    let client = PlaybackClient(address: "file:///test")
    let model = PlayerModel(client: client, downloads: nil)
    model.info = try SessionInfo(jsonUTF8Bytes: Data(#"{"duration":1419}"#.utf8))
    model.current = 105
    model.speed = 2
    model.paused = false
    model.buffer = 600
    model.skips.plan = EpisodeSkips(
      revision: 1, duration: 1419,
      segments: [.init(kind: "ed", start: 1234, end: 1316, action: "manual")])
    let rows = try [numberedEpisode(1, 11), numberedEpisode(1, 12), numberedEpisode(2, 1)]
    let screen = PlayerScreen(
      client: client, clip: rows[1], episodes: rows, mode: "auto", model: model)
    let controls = screen.phoneControls(showBars: true)
    let renderer = ImageRenderer(
      content: controls.frame(width: 760, height: 350).background(.black))
    let image = try #require(renderer.uiImage)
    #expect(image.size == CGSize(width: 760, height: 350))
    let pixels = try #require(image.cgImage?.dataProvider?.data)
    let bytes = try #require(CFDataGetBytePtr(pixels))
    let stride = try #require(image.cgImage?.bytesPerRow)
    for center in [288, 380, 472] {
      let lit = (140..<200).contains { row in
        ((center - 15)...(center + 15)).contains { column in
          bytes[row * stride + column * 4 + 1] > 200
        }
      }
      #expect(lit)
    }
    #expect(screen.step(1)?.row == rows[2] && screen.step(-1)?.row == rows[0])
    Attachment.record(try #require(image.pngData()), named: "player-controls.png")
  }
#endif
