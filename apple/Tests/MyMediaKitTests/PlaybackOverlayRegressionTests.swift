#if os(macOS)
  import AVFoundation
  import AppKit
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @MainActor
  private final class OverlayFixture {
    let model: PlayerModel
    let screen: PlayerScreen
    let rows: [Clip]
    let presentation = PlaybackPresentation()
    let window: NSWindow
    let domain = UUID().uuidString
    let defaults: UserDefaults

    init(position: Double = 0) throws {
      defaults = try #require(UserDefaults(suiteName: domain))
      defaults.set(true, forKey: "queuePause")
      defaults.set(false, forKey: "matchCinemaDisplay")
      let client = PlaybackClient(address: "file:///invalid")
      model = PlayerModel(client: client, downloads: nil)
      model.info = .with {
        $0.duration = 600
        $0.speed = 1
        $0.chapters = [
          .with {
            $0.seconds = 45
            $0.title = "第一章"
          }
        ]
      }
      model.current = position
      model.reviewAt = 0
      rows = (1...3).map { episode in
        Clip.with {
          $0.id = "fixture-\(episode)"
          $0.episode = String(episode)
          $0.season = "1"
          $0.series = "潮汐来信"
          $0.playable = true
        }
      }
      screen = PlayerScreen(
        client: client, clip: rows[0], episodes: rows, mode: "auto", model: model,
        exactVersion: true)
      window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 900, height: 500), styleMask: .borderless,
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      presentation.window = window
    }

    func mount(_ content: some View) async throws {
      let host = NSHostingView(
        rootView: content.frame(width: 900, height: 500)
          .environment(\.playbackPresentation, presentation)
          .defaultAppStorage(defaults))
      window.contentView = host
      window.orderBack(nil)
      host.layoutSubtreeIfNeeded()
      try await settle()
    }

    func settle() async throws {
      try await Task.sleep(for: .milliseconds(260))
      window.contentView?.layoutSubtreeIfNeeded()
    }

    func close() {
      window.orderOut(nil)
      window.contentView = nil
      model.info = nil
      model.close()
      defaults.removePersistentDomain(forName: domain)
    }

    func send(_ type: NSEvent.EventType, _ horizontal: Double, _ vertical: Double) throws {
      let event = try #require(
        NSEvent.mouseEvent(
          with: type, location: CGPoint(x: horizontal, y: vertical), modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
      window.sendEvent(event)
    }

    func click(_ horizontal: Double, _ vertical: Double) async throws {
      try send(.leftMouseDown, horizontal, vertical)
      try send(.leftMouseUp, horizontal, vertical)
      try await settle()
    }

  }

  extension PlayerWindowTests {
    @Suite(.serialized) @MainActor
    struct PlaybackOverlayRegression {
      @Test func cancellingCountdownOffersReplayWithoutClosingTheWindow() async throws {
        let test = try OverlayFixture(position: 600)
        defer { test.close() }
        test.model.finishPlayback()
        try await test.mount(test.screen)
        try await test.click(700, 189)  // 取消连播
        try #require(test.model.paused && test.model.ended)
        try await test.click(700, 267)  // 重新播放本集
        #expect(test.model.current == 0 && !test.model.ended)
        #expect(!test.model.paused && !test.model.finished && test.window.isVisible)
      }

      @Test func playNowPromotesOnlyTheOfferedEpisode() async throws {
        let test = try OverlayFixture(position: 600)
        let next = PlayerModel(client: test.model.client, downloads: nil)
        defer {
          test.close()
          next.info = nil
          next.close()
        }
        next.info = test.model.info
        next.reviewAt = 0
        test.model.nextID = test.rows[1].id
        test.model.warm = next
        test.model.finishPlayback()
        try await test.mount(test.screen)
        try await test.click(700, 257)  // 立即播放
        #expect(test.model.finished && test.model.warm == nil)
        #expect(!next.paused && !next.finished && next.current == 0)
      }

      @Test func resumeBannerStartsOverWithoutOpeningAnotherSession() async throws {
        let test = try OverlayFixture(position: 572)
        defer { test.close() }
        try await test.mount(test.screen)
        try await test.click(514, 396)
        #expect(test.model.current == 0)
        #expect(!test.model.paused && !test.model.finished)
      }

      @Test func lastEpisodeTimerStopsOnlyAtTheEnd() async throws {
        let test = try OverlayFixture(position: 572)
        defer { test.close() }
        try await test.mount(test.screen)
        try await test.click(691, 46)  // 定时关闭
        try await test.click(660, 295)  // 本集结束后停止
        try #require(test.window.isVisible)
        test.model.finishPlayback()
        let deadline = ContinuousClock.now + .seconds(3)
        while (test.window.isVisible || !test.model.paused) && ContinuousClock.now < deadline {
          try await Task.sleep(for: .milliseconds(20))
        }
        #expect(!test.window.isVisible && test.model.paused)
      }

      @Test func chaptersAndDurationAloneDoNotShowSkipActions() throws {
        let test = try OverlayFixture()
        defer { test.close() }
        test.model.reviewAt = nil
        for time in [7.0, 572.0] {
          test.model.current = time
          let host = NSHostingView(rootView: test.screen.skipAction)
          #expect(host.fittingSize == .zero)
        }
      }

      @Test func markedOpeningAndEndingJumpToTheirExactEnds() async throws {
        let test = try OverlayFixture(position: 7)
        defer { test.close() }
        test.model.reviewAt = nil
        test.model.skips.plan = EpisodeSkips(
          revision: 1, duration: 600,
          segments: [
            .init(kind: "op", start: 5, end: 35, action: "manual"),
            .init(kind: "ed", start: 550, end: 580, action: "manual"),
          ])
        try await test.mount(test.screen)
        try await test.click(818, 154)
        #expect(test.model.current == 35)
        test.model.seek(572)
        try await test.settle()
        try await test.click(818, 154)
        #expect(test.model.current == 580)
      }

      @Test func queueTemporarilyPausesOnlyWhenItWasPlaying() async throws {
        let test = try OverlayFixture()
        defer { test.close() }
        try await test.mount(test.screen)
        for paused in [true, false] {
          test.model.pause(paused)
          try await test.click(609, 46)  // 选集
          try #require(test.model.paused)
          try await test.click(140, 220)
          #expect(test.model.paused == paused)
        }
      }

      @Test func outputLossCancelsBoostAndOnlyThePlayerWindowCanInterrupt() async throws {
        let test = try OverlayFixture()
        defer { test.close() }
        let model = test.model
        try await test.mount(test.screen)
        model.pause(false)
        NotificationCenter.default.post(
          name: NSWindow.didBecomeKeyNotification, object: test.window)
        NotificationCenter.default.post(
          name: NSWindow.didMiniaturizeNotification, object: NSWindow())
        try await test.settle()
        #expect(!model.paused)
        NotificationCenter.default.post(
          name: NSWindow.didMiniaturizeNotification, object: test.window)
        try await test.settle()
        #expect(model.paused)
        model.pause(false)
        model.setRate(2, boost: true)
        test.screen.headphonesChanged(false)
        #expect(model.paused && !model.temporary && model.speed == 1)
        test.screen.headphonesChanged(true)
        #expect(model.paused)
      }

      @Test func movingTimelinePreviewsBeforeCommittingAndMuteRestoresPlayerVolume() async throws {
        let test = try OverlayFixture(position: 30)
        defer { test.close() }
        test.model.info?.url = "/play/fixture/video"
        try await test.mount(test.screen)
        try await test.click(173, 46)
        #expect(test.model.native.volume == 0)
        try await test.click(173, 46)
        #expect(test.model.native.volume == 1)
        try test.send(.leftMouseDown, 280, 81)
        try await test.settle()
        try test.send(.leftMouseDragged, 500, 81)
        try await test.settle()
        #expect(test.model.current == 30)
        try test.send(.leftMouseUp, 500, 81)
        try await test.settle()
        #expect((340...400).contains(test.model.current))
        #expect(test.model.jumpOrigin == 30)
      }

      @Test func surfaceTapsHonorTheControlLock() async throws {
        let test = try OverlayFixture()
        defer { test.close() }
        for locked in [true, false] {
          let controls = PlaybackGestures(
            model: test.model, locked: locked, seconds: 10, volume: .constant(1),
            dimming: .constant(0), visible: .constant(true), interaction: .constant(.distantPast))
          try await test.mount(Color.black.contentShape(Rectangle()).modifier(controls))
          try await test.click(450, 250)
          try await Task.sleep(for: .seconds(NSEvent.doubleClickInterval))
          #expect(test.model.paused == locked)
        }
      }

      @Test func shortcutsCycleTracksAndRememberTheExplicitCaptionSelection() throws {
        let test = try OverlayFixture()
        defer { test.close() }
        let model = test.model
        model.info?.tracks = ["audio en", "audio ja"]
        model.info?.sidecars = ["show.zh.srt", "show.en.srt"]
        model.subtitle = "no"
        model.restoreCaptionAt = 85
        let captions = model.availableTracks("sid")
        try #require(captions.count == 2)
        func send(_ key: String, flags: NSEvent.ModifierFlags = []) throws -> Bool {
          let event = try #require(
            NSEvent.keyEvent(
              with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
              windowNumber: test.window.windowNumber, context: nil, characters: key,
              charactersIgnoringModifiers: key, isARepeat: false, keyCode: 0))
          return test.screen.handleKey(event)
        }
        try #require(try send("s"))
        #expect(model.subtitle == captions[0] && model.restoreCaptionAt == nil)
        model.selectTrack("sid", value: captions[1])
        try #require(try send("s"))
        #expect(model.subtitle == "no" && model.previousCaption == captions[1])
        try #require(try send("s"))
        #expect(model.subtitle == captions[1])
        for expected in ["1", "2", "1"] {
          try #require(try send("a"))
          #expect(model.audio == expected)
        }
        try #require(try send("?", flags: .shift))
        #expect(try !send("a", flags: .command))
        #expect(try !send("s", flags: .control))
        #expect(model.audio == "1" && model.subtitle == captions[1])
      }
    }
  }
#endif
