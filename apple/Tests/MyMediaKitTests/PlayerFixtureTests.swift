#if os(macOS)
  import AVKit
  import AppKit
  @testable import MyMediaUI
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Test @MainActor func serverControlsPlaybackCacheBudget() {
    let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
    var session = SessionInfo()
    session.playbackCacheMode = "disk"
    session.playbackCacheMib = 256
    model.applyCachePolicy(session, preload: true)
    #expect(model.limit == 32 && model.cache == "disk")
    model.applyCachePolicy(session, preload: false)
    #expect(model.limit == 256 && model.cache == "disk")
    for mode in ["memory", "hybrid"] {
      session.playbackCacheMode = mode
      session.playbackCacheMib = 16
      model.applyCachePolicy(session, preload: true)
      #expect(model.limit == 16 && model.cache == mode)
    }
    session.playbackCacheMib = .max
    model.applyCachePolicy(session, preload: false)
    #expect(model.limit == 128 && model.cache == "memory")
    model.applyCachePolicy(SessionInfo(), preload: false)
    #expect(model.limit == 128 && model.cache == "memory")
  }

  @Test(
    .serialized, .enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_FIXTURE"] != nil),
    arguments: [false, true])
  @MainActor func nativePlayerWindowControls(titled: Bool) async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_FIXTURE"])
    try await verifyWindow(titled: titled, path: path)
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_KEYBOARD_VIDEO"] != nil))
  @MainActor func livePlaybackWindowArrowTapHoldAndRelease() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_KEYBOARD_VIDEO"])
    try await verifyWindow(titled: false, path: path)
  }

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
    NSGraphicsContext.current = try #require(NSGraphicsContext(bitmapImageRep: bitmap))
    control.draw(control.bounds)
    #expect(bitmap.colorAt(x: 42, y: 20)?.alphaComponent == 0)
    control.highlight(true)
    control.draw(control.bounds)
    let center = try #require(bitmap.colorAt(x: 42, y: 20))
    #expect(center.alphaComponent > 0.2)
    #expect(bitmap.colorAt(x: 0, y: 0)?.alphaComponent == 0)
  }

  @Test @MainActor func fullscreenPlayerReturnHitTesting() async throws {
    try await verifyWindow(titled: true, path: nil)
  }

  // Swift Testing has no foreground app to make this window key.
  private final class FixtureWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    // Without a display, entering a real fullscreen Space yields a zero-sized window.
    var simulate = false
    var simulatedFullscreen = false
    var frontRequests = 0
    var deferExitNotification = false

    override func makeKeyAndOrderFront(_ sender: Any?) {
      frontRequests += 1
      super.makeKeyAndOrderFront(sender)
    }

    convenience init(titled: Bool, simulate: Bool) {
      self.init(
        contentRect: NSRect(x: 0, y: 0, width: 960, height: 540),
        styleMask: titled && !simulate
          ? [.titled, .fullSizeContentView, .resizable] : [.borderless, .resizable],
        backing: .buffered,
        defer: false)
      isReleasedWhenClosed = false
      title = "MyMedia Player Fixture"
      self.simulate = simulate
    }

    override var styleMask: NSWindow.StyleMask {
      get { simulatedFullscreen ? super.styleMask.union(.fullScreen) : super.styleMask }
      set { super.styleMask = newValue }
    }
    override func toggleFullScreen(_ sender: Any?) {
      if !simulate {
        super.toggleFullScreen(sender)
        return
      }
      simulatedFullscreen.toggle()
      if !simulatedFullscreen && deferExitNotification { return }
      NotificationCenter.default.post(
        name: simulatedFullscreen
          ? NSWindow.didEnterFullScreenNotification : NSWindow.didExitFullScreenNotification,
        object: self)
    }
  }

  @Test @MainActor func pipRestoresOnlyItsAttachedPlayerBeforeScrubbing() async throws {
    guard AVPictureInPictureController.isPictureInPictureSupported() else { return }
    let window = FixtureWindow(titled: false, simulate: true)
    let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
    defer {
      model.close()
      window.close()
    }
    window.contentView = NSHostingView(rootView: InlinePlayer(model: model, standardRange: false))
    window.orderFront(nil)
    for _ in 0..<100 where model.floating == nil {
      try await Task.sleep(for: .milliseconds(10))
    }
    let controller = try #require(model.floating)
    let surface = try #require(controller.delegate as? PlaybackSurface)
    let initial = window.frontRequests
    var results: [Bool] = []
    func restore() {
      surface.pictureInPictureController(
        controller,
        restoreUserInterfaceForPictureInPictureStopWithCompletionHandler: {
          results.append($0)
        })
    }
    for fullscreen in [false, true] {
      window.simulatedFullscreen = fullscreen
      surface.pictureInPictureControllerDidStartPictureInPicture(controller)
      #expect(!window.simulatedFullscreen)
      restore()
      surface.pictureInPictureControllerDidStopPictureInPicture(controller)
      #expect(window.simulatedFullscreen == fullscreen)
      #expect(model.native === surface.video.player && !model.finished)
    }
    #expect(window.frontRequests == initial + 4)
    // Closing PiP without requesting restoration must not steal focus.
    surface.pictureInPictureControllerDidStopPictureInPicture(controller)
    #expect(window.frontRequests == initial + 4)
    // A quick restore can beat AppKit's exit animation. Do not toggle
    // fullscreen twice during the same transition.
    window.deferExitNotification = true
    surface.pictureInPictureControllerDidStartPictureInPicture(controller)
    restore()
    surface.pictureInPictureControllerDidStopPictureInPicture(controller)
    #expect(!window.simulatedFullscreen)
    NotificationCenter.default.post(name: NSWindow.didExitFullScreenNotification, object: window)
    #expect(window.simulatedFullscreen)
    restore()
    model.floating = nil
    surface.pictureInPictureControllerDidStopPictureInPicture(controller)
    restore()
    model.floating = controller
    window.contentView = nil
    restore()
    #expect(results == [true, true, true, true, false, false])
    #expect(window.frontRequests == initial + 7)
  }

  @Test @MainActor func exitingFullscreenAndReplacingPlaybackLeaveSourceUntouched() async throws {
    let source = FixtureWindow(titled: false, simulate: true)
    source.simulatedFullscreen = true
    let initialFrame = source.frame
    let player = FixtureWindow(titled: false, simulate: true)
    let presentation = PlaybackPresentation()
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let first = PlayerModel(client: client, downloads: nil)
    let next = PlayerModel(client: client, downloads: nil)
    defer {
      player.close()
      source.close()
      first.close()
      next.close()
    }
    func play(_ model: PlayerModel) {
      model.info = SessionInfo.with { $0.duration = 360 }
      model.reviewAt = 0
      let screen = PlayerScreen(
        client: client, clip: Clip(), episodes: [], mode: "auto", model: model)
      presentation.present(screen, from: source)
    }
    play(first)
    presentation.window = player
    player.simulatedFullscreen = true
    player.contentView = NSHostingView(rootView: PlaybackWindowContent(presentation: presentation))
    player.makeKeyAndOrderFront(nil)
    try await Task.sleep(for: .milliseconds(300))
    player.toggleFullScreen(nil)
    #expect(!first.finished && !player.simulatedFullscreen)
    play(next)
    try await Task.sleep(for: .milliseconds(300))
    #expect(first.finished && !next.finished)
    #expect(presentation.window === player)
    #expect(!player.simulatedFullscreen)
    player.close()
    try await Task.sleep(for: .milliseconds(300))
    #expect(next.finished)
    #expect(source.simulatedFullscreen && source.frame == initialFrame)
    #expect(presentation.request == nil)
  }

  @Test @MainActor func fullscreenWaitsForVisiblePlayerAndDoesNotReenterAfterEscape() {
    let player = FixtureWindow(titled: false, simulate: true)
    let source = FixtureWindow(titled: false, simulate: true)
    defer {
      player.close()
      source.close()
    }
    let host = PlaybackPresentation()
    host.present(Text("Video"), from: source)
    player.collectionBehavior = [.fullScreenNone]
    host.attach(player, startFullscreen: true)
    #expect(player.collectionBehavior.contains(.fullScreenPrimary))
    #expect(!player.collectionBehavior.contains(.fullScreenNone))
    host.enterFullscreenIfReady(player)
    #expect(!player.simulatedFullscreen)
    player.makeKeyAndOrderFront(nil)
    host.enterFullscreenIfReady(source)
    #expect(!source.simulatedFullscreen && !player.simulatedFullscreen)
    host.enterFullscreenIfReady(player)
    #expect(player.simulatedFullscreen)
    player.toggleFullScreen(nil)
    host.enterFullscreenIfReady(player)
    #expect(!player.simulatedFullscreen)
    host.toggleFullscreen()
    #expect(player.simulatedFullscreen)
    host.toggleFullscreen()
    #expect(!player.simulatedFullscreen)
  }

  @MainActor private func verifyWindow(titled: Bool, path: String?) async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    model.reviewAt = 0
    model.info = SessionInfo.with { $0.duration = 40 }
    if let path {
      model.native.replaceCurrentItem(with: AVPlayerItem(url: URL(fileURLWithPath: path)))
    }
    let clip = Clip.with {
      $0.id = "fixture"
      $0.title = String(repeating: "穿越星海的旅行者", count: 12)
      $0.season = "1"
      $0.episode = "2"
      $0.playable = true
    }
    var neighbor = clip
    neighbor.id = "previous"
    neighbor.episode = "1"
    model.skips.plan = EpisodeSkips(
      revision: 1, duration: 40, segments: [.init(kind: "op", start: 0, end: 16, action: "manual")])
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: [neighbor, clip], mode: "auto", model: model)
    let window = FixtureWindow(titled: titled, simulate: path == nil)
    let presentation = PlaybackPresentation()
    presentation.present(screen, from: nil)

    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    defaults.set(false, forKey: "startFullscreen")
    if window.simulate
      || (titled && ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_FULLSCREEN"] != nil)
    {
      defaults.set(true, forKey: "startFullscreen")
    }
    window.contentView = NSHostingView(
      rootView: PlaybackWindowContent(presentation: presentation).defaultAppStorage(defaults))
    window.center()
    window.makeKeyAndOrderFront(nil)
    defer {
      window.close()
      model.close()
    }
    for _ in 0..<100 where presentation.window == nil {
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(presentation.window === window)
    try await Task.sleep(for: .seconds(1))
    try await verifyControls(
      window, presentation: presentation, model: model, defaults: defaults, titled: titled)
  }

  @MainActor private func verifyControls(
    _ window: FixtureWindow, presentation: PlaybackPresentation, model: PlayerModel,
    defaults: UserDefaults,
    titled: Bool
  ) async throws {
    if defaults.bool(forKey: "startFullscreen") {
      try #require(window.styleMask.contains(.fullScreen))
    }
    let button = try checkPlayerReturnButton(window)
    let rect = button.convert(button.bounds, to: nil)
    if window.simulate {
      let initialSize = try #require(window.contentView).bounds.size
      for size in [CGSize(width: 560, height: 360), initialSize] {
        window.toggleFullScreen(nil)
        window.setContentSize(size)
        try await Task.sleep(for: .milliseconds(250))
        _ = try checkPlayerReturnButton(window)
      }
    }
    try await checkDrag(window, defaults: defaults)
    if !titled {
      try await checkArrowKeys(window, model: model)
      return
    }
    // NSButton tracks the mouse synchronously. Queue the release before dispatching the press.
    func clickEvent(_ type: NSEvent.EventType) throws -> NSEvent {
      try #require(
        NSEvent.mouseEvent(
          with: type, location: NSPoint(x: rect.midX, y: rect.midY), modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0))
    }
    // SwiftPM has no application event loop to finish native mouse tracking.
    // The frame hit tests above still verify that the button receives the click.
    if window.simulate || !NSApp.isRunning {
      button.performClick(nil)
    } else {
      let press = try clickEvent(.leftMouseDown)
      NSApp.postEvent(try clickEvent(.leftMouseUp), atStart: true)
      window.sendEvent(press)
    }
    try await Task.sleep(for: .milliseconds(500))
    #expect(presentation.window == nil)
    #expect(presentation.request == nil)
    #expect(!window.isVisible)
    #expect(model.finished)
  }

  @MainActor private func checkDrag(_ window: NSWindow, defaults: UserDefaults) async throws {
    if ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_DRAG"] != nil {
      let key = "playerBar.vertical"
      func mouse(_ type: NSEvent.EventType, y vertical: CGFloat) {
        let event = NSEvent.mouseEvent(
          with: type, location: CGPoint(x: 480, y: vertical), modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
        if let event { window.sendEvent(event) } else { Issue.record("Missing mouse event") }
      }
      mouse(.leftMouseDown, y: 96)
      mouse(.leftMouseDragged, y: 120)
      mouse(.leftMouseDragged, y: 256)
      mouse(.leftMouseUp, y: 256)
      try await Task.sleep(for: .milliseconds(200))
      let height = try #require(defaults.object(forKey: key) as? Double)
      #expect(height > 0.4 && height < 0.7)
    }
    if let output = ProcessInfo.processInfo.environment["MYMEDIA_PLAYER_SNAPSHOT"] {
      try String(window.windowNumber).write(toFile: output, atomically: true, encoding: .utf8)
      try await Task.sleep(for: .milliseconds(550))
    }
  }

  @MainActor private func checkArrowKeys(_ window: NSWindow, model: PlayerModel) async throws {
    #expect(model.native.currentItem?.status == .readyToPlay)
    if AVPictureInPictureController.isPictureInPictureSupported() { #expect(model.floating != nil) }
    func arrow(_ code: UInt16, down: Bool) throws {
      let value = code == 124 ? "\u{f703}" : "\u{f702}"
      let event = try #require(
        NSEvent.keyEvent(
          with: down ? .keyDown : .keyUp, location: .zero,
          modifierFlags: [.function, .numericPad], timestamp: ProcessInfo.processInfo.systemUptime,
          windowNumber: window.windowNumber, context: nil, characters: value,
          charactersIgnoringModifiers: value, isARepeat: false, keyCode: code))
      NSApp.sendEvent(event)
    }
    try arrow(124, down: true)
    try arrow(124, down: false)
    try await Task.sleep(for: .milliseconds(450))
    #expect(model.current > 0)
    let position = model.current
    try arrow(123, down: true)
    try await Task.sleep(for: .milliseconds(660))
    #expect(model.scanDirection == -1)
    try arrow(123, down: false)
    #expect(model.scanDirection == 0 && model.paused && model.current < position)
    try arrow(124, down: true)
    try await Task.sleep(for: .milliseconds(560))
    #expect(model.actualSpeed == 2 && !model.paused)
    try arrow(124, down: false)
    #expect(model.scanDirection == 0 && model.paused)
  }
#endif
