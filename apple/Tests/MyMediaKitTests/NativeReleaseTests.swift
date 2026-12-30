#if os(macOS)
  import AppKit
  import AVFoundation
  import MediaPlayerCore
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @MainActor struct NativeReleaseTests {
    @Test func phoneDestinationsHandleUnreachableServer() async throws {
      let client = PlaybackClient(address: "http://127.0.0.1:1")
      for target in [PhoneActions.Destination.search("星空"), .item("missing"), .resume, .downloads] {
        try await render(PhoneDestination(client: client, target: target))
      }
      try await render(UpdatePanel(server: client.address))
      _ = MediaCommands().body
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_ITEM"] != nil))
    func itemShortcutLoadsCurrentClip() async throws {
      let environment = ProcessInfo.processInfo.environment
      let client = PlaybackClient(address: try #require(environment["MYMEDIA_PLAYBACK_URL"]))
      let item = try #require(environment["MYMEDIA_ITEM"])
      try await render(PhoneDestination(client: client, target: .item(item)))
      #expect(try await client.clips([item]).first?.id == item)
    }

    @Test func livePosterUsesLocalCoverAndBoundsActivityPayload() async throws {
      var clip = Clip()
      #expect(LivePoster(clip: clip, server: "https://home", local: nil) == nil)
      clip.thumbnail = "/images/posters/a-960-q82-v1.webp"
      let online = LivePoster(clip: clip, server: "https://home", local: nil)
      #expect(online?.url?.lastPathComponent == "a-240-q82-v1.webp")
      let broken = LivePoster(clip: nil, server: "", local: Data([1, 2]))
      #expect(await broken?.thumbnail() == nil)
      let image = NSImage(size: NSSize(width: 320, height: 180), flipped: false) { rect in
        NSColor.blue.setFill()
        rect.fill()
        return true
      }
      let offline = LivePoster(clip: nil, server: "", local: try #require(image.tiffRepresentation))
      let result = await offline?.thumbnail()
      let bytes = try #require(result)
      #expect(bytes.count <= 2250)
      let cover = try #require(NSBitmapImageRep(data: bytes))
      #expect(cover.pixelsWide * 3 == cover.pixelsHigh * 2)
    }

    @Test func downloadActivityIsScopedToCurrentServer() throws {
      let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: directory) }
      let store = try DownloadStore(directory: directory)
      let actions = PhoneActions()
      var updates: [PhoneActions.Status?] = []
      actions.publish = { if $0 { updates.append($1) } }
      var clip = Clip()
      clip.id = "one"
      clip.path = "one.mp4"
      clip.playable = true
      clip.title = "第一集"
      let row = try store.entry("home", clip: clip)
      row.queued = true
      row.received = 25
      row.size = 100
      try store.context.save()
      actions.publishDownloads(store, server: "elsewhere")
      actions.publishDownloads(store, server: "home")
      store.active = row.key
      store.bytesPerSecond = 2048
      actions.publishDownloads(store, server: "home")
      try #require(updates.count == 3)
      #expect(updates[0] == nil && updates[1]?.progress == 0.25)
      #expect(updates[2]?.title == row.title && updates[2]?.metric.hasSuffix("/s") == true)
      #expect(updates[1]?.phase == "等待下载" && updates[1]?.metric == "")
      #expect(updates[2]?.phase == "正在下载" && updates[2]?.summary == "待完成 1 项")
      #expect(updates[2]?.detail.contains(" / ") == true)
      row.size = 0
      actions.publishDownloads(store, server: "home")
      #expect(updates.last??.progress == nil && updates.last??.phase == "服务器准备中")
      #expect(updates.last??.metric == "" && updates.last??.detail == "正在准备离线副本")
    }

    @Test func unavailablePictureInPicturePreservesReverseScanSession() async throws {
      let model = PlayerModel(client: PlaybackClient(address: "file:///offline"), downloads: nil)
      defer {
        model.info = nil
        model.close()
      }
      var info = SessionInfo()
      info.duration = 90
      model.info = info
      model.current = 50
      model.paused = true
      model.toggleWindow()
      #expect(model.floating == nil && model.paused)
      let scan = PlaybackScan(model)
      defer { scan.cancel() }
      scan.press(-1, at: ProcessInfo.processInfo.systemUptime - 1)
      // AppKit rendering in parallel tests may monopolize the main actor.
      // Give both the hold timer and the reverse seek task a chance to run.
      for _ in 0..<60 {
        if model.current < 50 { break }
        try await Task.sleep(for: .milliseconds(25))
      }
      #expect(model.current < 50)
      scan.release(-1, seconds: 10, at: ProcessInfo.processInfo.systemUptime)
      #expect(model.scanDirection == 0 && model.paused)
      model.stopPictureInPicture()
      #expect(model.floating == nil)
    }

    @Test func animatedCaptionRendersAtVideoAspectAndWithUnknownSize() async throws {
      let raw = #"""
        [Script Info]
        PlayResX: 320
        PlayResY: 180
        [Events]
        Dialogue: 0,0:00:01.00,0:00:09.00,Default,,0,0,0,,{\an5\b1\i1\move(60,90,260,90)}字幕
        """#
      let captions = try SubtitleWindow.sidecar(Data(raw.utf8), name: "clip.ass")
      #expect(captions.text(at: 2) == "字幕")
      for size in [CGSize.zero, CGSize(width: 3840, height: 2160)] {
        try await render(ScriptCaptions(window: captions, time: 2, video: size))
      }
    }
  }
#endif

#if os(macOS)
  extension NativeReleaseTests {
    @Test func fileDetailsIncludeSubtitleAndArtworkVariants() async throws {
      let client = PlaybackClient(address: "http://127.0.0.1:1")
      var clip = Clip()
      clip.id = "file"
      clip.path = "/movies/片名.mkv"
      clip.chineseSubtitles = "track"
      clip.title = "测试影片"
      clip.thumbnail = "/images/posters/example.webp"
      let selector = VersionSelector(
        client: client, library: "movies", clip: clip, selected: .constant(nil))
      try await render(selector.fileInformation("HEVC · 12 bit"))
      let profile = CreditProfile(store: ShelfStore.shared(client), person: Favorite())
      try await render(profile.filterForm)
      let poster = DetailHero(
        client: client, item: clip, episodes: [], position: 25, play: { _ in },
        controls: { EmptyView() })
      try await render(poster)
      try await render(poster.banner(Image(systemName: "film")))
      for key in ["logo", "backdrop"] {
        clip.fields.append(
          .with {
            $0.key = key
            $0.value = "/images/missing.webp"
          })
      }
      try await render(
        DetailHero(
          client: client, item: clip, episodes: [], position: nil, play: { _ in },
          controls: { EmptyView() }))
    }

    @Test func horizontalBackSwipeRejectsVerticalAndScrollableContent() throws {
      let sensor = BackSwipe.Sensor()
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: .borderless,
        backing: .buffered, defer: false)
      window.contentView = sensor
      defer {
        window.contentView = nil
        sensor.stop()
      }
      var count = 0
      sensor.back = { count += 1 }
      func swipe(_ phase: NSEvent.Phase, _ width: CGFloat, _ height: CGFloat = 0) -> Bool {
        sensor.consume(
          phase: phase, point: CGPoint(x: 40, y: 40), delta: CGSize(width: width, height: height),
          window: window)
      }
      #expect(sensor.hitTest(.zero) == nil)
      #expect(!swipe(.changed, 100))
      #expect(!swipe(.began, 20, 40))
      #expect(!swipe(.changed, 100))
      #expect(!swipe(.began, 45))
      #expect(swipe(.changed, 50))
      #expect(!swipe(.changed, 100))
      let scroll = NSScrollView(frame: sensor.bounds)
      scroll.documentView = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 300))
      window.contentView = scroll
      #expect(!swipe(.began, 100))
      #expect(count == 1)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"] != nil))
    func unbufferedSeekCompletesBeforeResuming() async throws {
      let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"])
      let client = PlaybackClient(address: "file:///offline")
      let model = PlayerModel(client: client, downloads: nil)
      defer {
        model.info = nil
        model.close()
      }
      var info = SessionInfo()
      info.bitrate = 60_000_000
      info.mode = "direct"
      info.duration = 100
      model.info = info
      let item = AVPlayerItem(url: URL(fileURLWithPath: path))
      model.native.replaceCurrentItem(with: item)
      for _ in 0..<100 where item.status == .unknown {
        try await Task.sleep(for: .milliseconds(20))
      }
      try #require(item.status == .readyToPlay)
      model.current = 50
      model.seekNative(info, interactive: true)
      for _ in 0..<100 where model.primingSeek { try await Task.sleep(for: .milliseconds(20)) }
      #expect(!model.primingSeek)
      model.native.replaceCurrentItem(
        with: AVPlayerItem(url: URL(fileURLWithPath: path + ".missing")))
      for _ in 0..<100 where model.native.currentItem?.status == .unknown {
        try await Task.sleep(for: .milliseconds(20))
      }
      model.tick(now: .now + .seconds(1))
      #expect(!model.error.isEmpty)
    }
  }
#endif

#if os(macOS)
  extension NativeReleaseTests {
    @Test func stalledDiscSessionStopsAfterFourRetries() {
      let model = PlayerModel(client: PlaybackClient(address: "http://127.0.0.1:1"), downloads: nil)
      defer {
        model.info = nil
        model.close()
      }
      var info = SessionInfo()
      info.discTitle = "1"
      info.url = "/play/session/original"
      info.duration = 180
      model.info = info
      model.paused = false
      let now = ContinuousClock.now
      for attempt in 1...5 {
        model.native.replaceCurrentItem(with: nil)
        model.tick(now: now + .seconds(10 * attempt))
        if attempt < 5 { #expect(model.error.isEmpty) }
      }
      #expect(model.paused && model.error.contains("播放中断"))
    }

    @Test(ExclusiveAppKitInput())
    func sessionExitHandlesWindowNotifications() async throws {
      let client = PlaybackClient(address: "http://127.0.0.1:1")
      let model = PlayerModel(client: client, downloads: nil)
      var info = SessionInfo()
      info.duration = 360
      model.info = info
      model.current = 120
      var clip = Clip()
      clip.id = "sample"
      let presentation = PlaybackPresentation()
      let player = PlayerScreen(
        client: client, clip: clip, episodes: [], mode: "auto", model: model)
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 850, height: 500), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      presentation.present(player, from: nil)
      presentation.window = window
      defer {
        model.info = nil
        window.contentView = nil
        window.close()
        model.close()
      }
      window.makeKeyAndOrderFront(nil)
      let view = NSHostingView(rootView: PlaybackWindowContent(presentation: presentation))
      window.contentView = view
      view.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(200))
      for name in [
        NSWindow.willEnterFullScreenNotification, NSWindow.didEnterFullScreenNotification,
        NSWindow.didChangeScreenNotification, NSWindow.willExitFullScreenNotification,
        NSWindow.didExitFullScreenNotification,
      ] {
        NotificationCenter.default.post(name: name, object: window)
        await Task.yield()
      }
      try sendArrowKeys(to: window)
      #expect(presentation.request != nil)
      window.close()
      #expect(presentation.request == nil)
      #expect(presentation.window == nil)
    }

    private func sendArrowKeys(to window: NSWindow) throws {
      for (type, key) in [
        (NSEvent.EventType.keyDown, UInt16(124)), (.keyUp, 124), (.keyDown, 123), (.keyUp, 123),
      ] {
        let event = try #require(
          NSEvent.keyEvent(
            with: type, location: .zero, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false,
            keyCode: key))
        NSApp.sendEvent(event)
      }
    }

    @Test func invalidRemoteBitmapAndUnsupportedFrameRate() async throws {
      let client = PlaybackClient(address: "http://127.0.0.1:1")
      var info = SessionInfo()
      info.url = "/play/test/original"
      info.sidecars = ["movie.idx", "movie.sup"]
      for index in [0, 1, 2] {
        await #expect(throws: Error.self) {
          try await info.bitmapCaption(index, client: client, local: nil)
        }
      }
      let display = CinemaDisplay()
      display.match(nil, fps: 24)
      display.match(NSScreen.main, fps: 0)
      display.restore()
      let player = PlayerModel(client: client, downloads: nil)
      #expect(!player.useCaptionOverlay("external-1"))
      player.close()
    }
  }
#endif

#if os(macOS)
  extension NativeReleaseTests {
    @Test func compactDownloadScopesAndExistingEpisodeVersions() async throws {
      func episode(_ number: Int) -> Clip {
        var item = Clip()
        item.series = "星空"
        item.title = "第\(number)集"
        item.libraryID = "cinema"
        item.season = "1"
        item.episode = String(number)
        item.id = item.episode
        item.path = "series-\(number).mp4"
        item.playable = true
        return item
      }
      let episodes = (1...4).map(episode)
      var otherVersion = episodes[1]
      otherVersion.id = "alternate"
      let local = OfflineCopy(server: "local", clip: otherVersion)
      let missing = DownloadStore.missing(
        after: episodes[0], rows: episodes, count: 3, existing: [local])
      #expect(missing.map(\.episode) == ["3", "4"])
      for scope in [DownloadSelection.Scope.current, .season, .custom] {
        let picker = DownloadSelection(clip: episodes[0], episodes: episodes, scope: scope) { _ in }
        let chosen = picker.selection(for: scope, preferred: episodes[0], custom: ["3", "4"])
        #expect(chosen.count == (scope == .current ? 1 : scope == .custom ? 2 : 4))
        try await render(picker.compactSelection(chosen))
      }
      let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: directory) }
      let store = try DownloadStore(directory: directory)
      let defaults = UserDefaults.standard
      let key = "smartDownloadCount"
      let original = defaults.object(forKey: key)
      defer { defaults.set(original, forKey: key) }
      defaults.set(2, forKey: key)
      let address = "http://127.0.0.1:1"
      store.scheduleNext(episodes[0], server: address)
      try await Task.sleep(for: .milliseconds(200))
      #expect(try store.allCopies(address).isEmpty)
    }

    @Test func watchOrderShowsSingleItemAndNoResults() async throws {
      let client = PlaybackClient(address: "http://127.0.0.1:1")
      var clip = Clip()
      clip.id = "single"
      clip.title = "单独影片"
      let movie = WatchCandidate(
        id: clip.id, season: "", episode: "", title: clip.title, air: nil, label: "",
        primaryWork: true, filename: "movie.mp4",
        plan: .init(relation: "movie", special: false, airRank: 0, storyRank: 0))
      for rows in [[], [movie]] {
        let order = WatchOrder(client: client, clip: clip) { _, id in
          #expect(id == "single")
          return rows
        }
        try await render(order)
      }
    }
  }
#endif
