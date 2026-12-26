import MediaPlayer
import SwiftUI
import Testing

@testable import MyMediaKit

#if os(iOS)
  import AVFoundation
  import AVKit
  import UIKit
#else
  import AppKit
#endif

#if os(iOS)
  @Test @MainActor func openingTaskEndsOnceOnCompletionOrExpiration() {
    for expires in [true, false] {
      var expire: (@MainActor @Sendable () -> Void)?
      var ended: [UIBackgroundTaskIdentifier] = []
      let id = UIBackgroundTaskIdentifier(rawValue: 42)
      let task = PlaybackOpeningTask(
        begin: {
          expire = $0
          return id
        }, end: { ended.append($0) })
      #expect(ended.isEmpty)
      if expires { expire?() }
      #expect(ended.count == (expires ? 1 : 0))
      task.finish()
      expire?()
      #expect(ended == [id])
    }
    let denied = PlaybackOpeningTask(
      begin: { _ in .invalid }, end: { _ in Issue.record("Ended invalid task") })
    denied.finish()
  }

  @Test @MainActor func promotingPreloadedEpisodeConfiguresMovieAudio() throws {
    let audio = AVAudioSession.sharedInstance()
    let previous = (audio.category, audio.mode, audio.categoryOptions)
    defer { try? audio.setCategory(previous.0, mode: previous.1, options: previous.2) }
    try audio.setCategory(.soloAmbient, mode: .default)
    let client = PlaybackClient(address: "http://127.0.0.1")
    let current = PlayerModel(client: client, downloads: nil)
    let next = PlayerModel(client: client, downloads: nil)
    defer {
      current.close()
      next.close()
    }
    next.native.replaceCurrentItem(with: AVPlayerItem(asset: AVMutableComposition()))
    next.info = SessionInfo()
    current.nextID = "next"
    current.warm = next
    #expect(next.paused && audio.category == .soloAmbient)
    try #require(current.take("next") === next)
    // The hostless simulator test runner can report protected data unavailable.
    // In that state only a remote play command for a ready item is allowed.
    if !UIApplication.shared.isProtectedDataAvailable {
      #expect(next.paused && audio.category == .soloAmbient)
      next.pause(false, remote: true)
      #expect(next.paused)
      next.ready = true
      next.pause(false, remote: true)
    }
    #expect(!next.paused && next.error.isEmpty)
    #expect(audio.category == .playback)
    #expect(audio.mode == .moviePlayback)
    next.pause(true)
    #expect(next.paused && next.native.rate == 0)
  }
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
      #expect(size.width == viewport.width)
      #expect(size.height == viewport.height)
      #expect(identities.count == 1)
    }
  }
#endif

@Test @MainActor func phoneCanvasKeepsPictureAlignedWithSystemOrientation() throws {
  for viewport in [CGSize(width: 390, height: 844), CGSize(width: 844, height: 390)] {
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

@Test @MainActor func doubleTapCenterTogglesPlaybackWithoutSeeking() throws {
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
  #expect(model.current == 37)
  tap(780)
  #expect(model.current == 52)
  var button = PhoneTransportTap()
  let now = ContinuousClock.now
  let first = button.accept(at: now)
  let second = button.accept(at: now + .milliseconds(140))
  let third = button.accept(at: now + .milliseconds(500))
  #expect(first && !second && third)
}

@Test @MainActor func playbackActivityRequiresSeparateOptIn() throws {
  let name = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: name))
  defer { defaults.removePersistentDomain(forName: name) }
  #expect(PhoneActions.activityEnabled(downloading: true, defaults: defaults))
  for live in [true, false] {
    defaults.set(live, forKey: "liveActivities")
    #expect(!PhoneActions.activityEnabled(downloading: false, defaults: defaults))
    #expect(PhoneActions.activityEnabled(downloading: true, defaults: defaults) == live)
  }
  defaults.set(true, forKey: "playbackLiveActivity")
  #expect(PhoneActions.activityEnabled(downloading: false, defaults: defaults))
  #expect(!PhoneActions.activityEnabled(downloading: true, defaults: defaults))
}

@Test @MainActor func systemPlaybackTracksVideoTimeRateAndTitlePrivacy() {
  let title = "示例 · S2 E12"
  let artwork = MPMediaItemArtwork(boundsSize: CGSize(width: 80, height: 120)) { @Sendable _ in
    #if os(iOS)
      UIImage()
    #else
      NSImage()
    #endif
  }
  let playing = MediaKeys.metadata(
    title: title, hidden: false, duration: 1420, position: 497, rate: 1.5, artwork: artwork)
  #expect(playing[MPMediaItemPropertyArtwork] as? MPMediaItemArtwork === artwork)
  #expect(playing[MPMediaItemPropertyTitle] as? String == title)
  #expect(playing[MPMediaItemPropertyPlaybackDuration] as? Double == 1420)
  #expect(playing[MPNowPlayingInfoPropertyElapsedPlaybackTime] as? Double == 497)
  #expect(playing[MPNowPlayingInfoPropertyPlaybackRate] as? Double == 1.5)
  #expect(
    playing[MPNowPlayingInfoPropertyMediaType] as? UInt == MPNowPlayingInfoMediaType.video.rawValue)
  let paused = MediaKeys.metadata(
    title: title, hidden: true, duration: 1420, position: 520, rate: 0, artwork: artwork)
  #expect(paused[MPMediaItemPropertyArtwork] == nil)
  #expect(paused[MPMediaItemPropertyTitle] as? String == "正在观看")
  #expect(paused[MPNowPlayingInfoPropertyPlaybackRate] as? Double == 0)
  #expect(paused[MPNowPlayingInfoPropertyElapsedPlaybackTime] as? Double == 520)
}

@Test @MainActor func resumeLeadInAndLateClockCannotEraseSavedEpisode() {
  var progress = ResumeCheckpoint()
  let start = progress.start(at: 840, back: 5, fromStart: false)
  #expect(start == 835)
  progress.advance(to: start + 1)
  #expect(progress.position == 840)
  progress.advance(to: 847)
  progress.advance(to: 6.68)
  #expect(progress.position == 847)
  progress.seek(to: 90)
  progress.advance(to: 91)
  #expect(progress.position == 91)
  let replay = progress.start(at: 847, back: 5, fromStart: true)
  #expect(replay == 0 && progress.position == 0)
}

@Test @MainActor func closingProgressRefreshesHomeOnlyAfterLatestWriteSucceeds() async throws {
  let server = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: server))
  defer { defaults.removePersistentDomain(forName: server) }
  let journal = ProgressJournal(storage: defaults)
  let store = ShelfStore.shared(PlaybackClient(address: server))
  store.preview = HomePreview(libraries: [], counts: nil, clips: [:])
  let before = ViewingChanges.shared.revision(server)
  let sample = try WatchRequest(
    jsonUTF8Bytes: Data(#"{"session":"episode4","position":840,"sequence":1}"#.utf8))
  let final = try WatchRequest(
    jsonUTF8Bytes: Data(#"{"session":"episode4","position":120,"sequence":2}"#.utf8))
  journal.record(sample, for: server)
  await journal.replay(server) { sent in
    if sent == sample {
      journal.record(final, for: server, closingLibrary: "anime")
    } else {
      throw URLError(.networkConnectionLost)
    }
  }
  #expect(store.preview != nil && ViewingChanges.shared.revision(server) == before)
  await journal.replay(server) { sent in
    #expect(sent == final)
  }
  #expect(store.preview == nil && ViewingChanges.shared.revision(server) == before + 1)
  #expect(journal.pending(server).isEmpty)
}
