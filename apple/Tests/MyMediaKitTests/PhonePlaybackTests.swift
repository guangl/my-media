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
  @Test @MainActor func onlyMarkedSkipsAndUndoAppearWhenPlaybackBarsToggle() throws {
    let client = PlaybackClient(address: "file:///test")
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    model.info = try SessionInfo(jsonUTF8Bytes: Data(#"{"duration":4095.062}"#.utf8))
    model.current = 82
    let rows = try (1...3).map { try numberedEpisode(1, $0) }
    let screen = PlayerScreen(
      client: client, clip: rows[1], episodes: rows, mode: "auto", model: model)
    for size in [CGSize(width: 760, height: 350), CGSize(width: 390, height: 844)] {
      var target: CGRect?
      for shown in [false, true] {
        func render(_ name: String) throws -> CGImage {
          let content = screen.phoneControls(showBars: shown)
            .frame(width: size.width, height: size.height).background(.black)
          let image = try #require(ImageRenderer(content: content).uiImage)
          let file = "\(name)-\(Int(size.width))-\(shown).png"
          Attachment.record(try #require(image.pngData()), named: file)
          return try #require(image.cgImage)
        }
        model.reviewAt = 0
        model.undoPosition = nil
        model.jumpOrigin = nil
        model.skips.plan = nil
        let empty = try render("baseline")
        model.reviewAt = nil
        let loading = try render("loading")
        model.skips.plan = EpisodeSkips(revision: 6, duration: 4095.062, segments: [])
        let unmarked = try render("unmarked")
        #expect(try changedControlBounds(from: empty, to: loading).isNull)
        #expect(try changedControlBounds(from: empty, to: unmarked).isNull)
        model.skips.plan = EpisodeSkips(
          revision: 6, duration: 4095.062,
          segments: [.init(kind: "op", start: 70, end: 120, action: "manual")])
        let skip = try render("skip")
        model.skips.plan = nil
        model.undoPosition = 0
        let undo = try render("undo-skip")
        model.jumpOrigin = 0
        let undoJump = try render("undo-jump")
        #expect(try changedControlBounds(from: undo, to: undoJump).isNull)
        for image in [skip, undo, undoJump] {
          let bounds = try changedControlBounds(from: empty, to: image)
          #expect(bounds.width > 80 && bounds.height < 60 && bounds.minX > size.width / 2)
          target = target ?? bounds
          #expect(bounds == target)
        }
      }
    }
  }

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

@Test @MainActor func endCountdownUsesMonotonicTimeEvenForWatchedRows() throws {
  let now = ContinuousClock.now
  let row = try Clip(jsonUTF8Bytes: Data(#"{"progress":{"watched":true}}"#.utf8))
  let next = AutoNext(row: row, now: now)
  #expect(next.remaining(at: now) == 5)
  #expect(next.remaining(at: now + .milliseconds(4999)) == 1)
  #expect(!next.due(at: now + .milliseconds(4999)))
  #expect(next.due(at: now + .seconds(5)))
  #expect(next.remaining(at: now + .seconds(15)) == 0)
}

@Test @MainActor func jumpBurstsClampAtEndAndKeepPausedState() throws {
  let model = PlayerModel(client: PlaybackClient(address: "file:///none"), downloads: nil)
  model.info = try SessionInfo(jsonUTF8Bytes: Data(#"{"duration":120}"#.utf8))
  model.current = 40
  let now = ContinuousClock.now
  model.skipBy(10, now: now)
  model.skipBy(10, now: now + .milliseconds(250))
  #expect(model.current == 60 && model.paused && model.feedback.amount == 20)
  model.skipBy(-5, now: now + .milliseconds(400))
  #expect(model.current == 55 && model.feedback.amount == -5)
  model.undoSkip()
  #expect(model.current == 60 && !model.canUndoSkip)
  model.paused = false
  model.jumpTo(130)
  #expect(model.paused && model.current == 120 && !model.ended)
  model.undoSkip()
  #expect(model.current == 60 && model.paused)
  model.close()
}

@Test func fineSeekingReducesHorizontalTravelOnlyAboveTheRail() {
  #expect(PlayerScrub.adjusted(start: 40, position: 240, vertical: 0) == 240)
  #expect(PlayerScrub.adjusted(start: 40, position: 240, vertical: -192) == 90)
  #expect(PlayerScrub.adjusted(start: 240, position: 40, vertical: -192) == 190)
}

#if os(iOS)
  @Observable private final class ShelfProbeState {
    var showCard = true
  }

  private struct ShelfProbePage: View {
    let state: ShelfProbeState
    let observe: (ShelfPlayback) -> Void
    var body: some View {
      VStack {
        if state.showCard {
          Text("继续观看")
          ShelfHostProbe(observe: observe)
        } else {
          ShelfHostProbe(observe: observe)
        }
      }
    }
  }

  private struct ShelfHostProbe: View {
    @Environment(ShelfPlayback.self) private var playback
    let observe: (ShelfPlayback) -> Void

    var body: some View {
      observe(playback)
      return Color.clear
    }
  }

  @Test @MainActor func phonePlaybackOwnerSurvivesRemovalOfContinueWatching() throws {
    let client = PlaybackClient(address: "file:///test")
    let episode = try Clip(
      jsonUTF8Bytes: Data(#"{"id":"second","episode":"2","playable":true}"#.utf8))
    var owner: ShelfPlayback?
    let state = ShelfProbeState()
    let host = ShelfProbePage(state: state) { owner = $0 }
      .modifier(ShelfPlaybackHost(client: client))
    let renderer = ImageRenderer(content: host)
    renderer.proposedSize = ProposedViewSize(width: 390, height: 844)
    _ = renderer.cgImage
    let presented = try #require(owner)
    presented.present(episode)
    owner = nil
    state.showCard = false
    renderer.proposedSize = ProposedViewSize(width: 844, height: 390)
    _ = renderer.cgImage
    #expect(owner === presented)
    #expect(owner?.selection?.clip == episode)
  }
#endif

#if os(iOS)
  @Test @MainActor func phoneAnimeLibraryRendersWithoutHomePlaybackHost() throws {
    let client = PlaybackClient(address: "file:///test")
    let episode = try Clip(
      jsonUTF8Bytes: Data(
        #"{"id":"episode","series":"番剧","libraryKind":"anime","episode":"2","playable":true}"#.utf8)
    )
    let store = ShelfStore.shared(client)
    var row = HomeRow(.recent)
    row.grid = true
    let cards = HomeCards(row: row, store: store, items: [episode], library: "anime")
    let renderer = ImageRenderer(content: cards.frame(width: 390, height: 600))
    #expect(renderer.cgImage != nil)
  }
#endif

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

@Test func visibleScenesDetectRemoteSessionChangesWithoutReplayingHistory() throws {
  #expect(ScenePhase.active.monitorsViewing && !ScenePhase.background.monitorsViewing)
  #if os(macOS)
    #expect(ScenePhase.inactive.monitorsViewing)
  #else
    #expect(!ScenePhase.inactive.monitorsViewing)
  #endif
  var stamp = ViewingSnapshot()
  let reply = try WatchReply(jsonUTF8Bytes: Data(#"{"latestUnix":43}"#.utf8))
  let changes = [WatchReply(), reply, reply].map { stamp.receive($0) }
  #expect(changes == [false, true, false])
}
