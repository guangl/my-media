#if os(macOS)
  import AVKit
  import Foundation
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @Test @MainActor func playerScrubKeepsInitialPositionUntilMovementAndClearsPreview() async throws
  {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var info = SessionInfo()
    info.url = "/play/example/video"
    #expect(PlayerScrub.seconds(at: -1, width: 300, duration: 120) == 0)
    #expect(PlayerScrub.seconds(at: 75, width: 300, duration: 120) == 30)
    #expect(PlayerScrub.seconds(at: 310, width: 300, duration: 120) == 120)
    #expect(PlayerScrub.seconds(at: 75, width: 0, duration: 120) == 0)
    var scrub = PlayerScrub()
    #expect(scrub.position(current: 55) == 55)
    #expect(await scrub.previewURL(client: client, info: info) == nil)
    let start = scrub.edit(true, current: 55)
    #expect(start == nil && scrub.dragging)
    #expect(scrub.position(current: 56) == 55)
    scrub.move(to: 94.75)
    let repeated = scrub.edit(true, current: 57)
    #expect(repeated == nil && scrub.position(current: 58) == 94.75)
    let preview = await scrub.previewURL(client: client, info: info)
    #expect(preview?.path == "/play/example/94.jpg")
    scrub.preview = preview
    try await render(scrub.feedback)
    let destination = scrub.edit(false, current: 59)
    #expect(destination == 94.75 && !scrub.dragging && scrub.preview == nil)
  }

  @Test @MainActor func lockedControlsIgnoreSeekAndBoostAndRestoreVolume() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    var info = SessionInfo()
    info.duration = 80
    model.info = info
    model.paused = false
    model.speed = 1.25
    @Bindable var presentation = PlaybackVisibility()
    let visible = $presentation.visible
    func controls(_ locked: Bool) -> PlaybackGestures {
      PlaybackGestures(
        model: model, locked: locked, seconds: 15,
        volume: .constant(1), dimming: .constant(0),
        visible: visible, interaction: .constant(.distantPast))
    }
    controls(true).toggleVisibility()
    #expect(presentation.visible)
    controls(false).toggleVisibility()
    #expect(!presentation.visible)
    controls(true).doubleTap(at: 90, width: 100)
    await controls(true).updateHold(true)
    #expect(model.current == 0 && !model.temporary)
    controls(false).doubleTap(at: 90, width: 100)
    #expect(model.current == 15)
    controls(false).doubleTap(at: 1, width: 100)
    #expect(model.current == 0)
    await controls(false).updateHold(true)
    #expect(model.temporary)
    try await render(
      PlayerScreen(client: client, clip: Clip(), episodes: [], mode: "auto", model: model).overlay)
    await controls(false).updateHold(false)
    #expect(!model.temporary && model.speed == 1.25)
    var volume = 0.35
    var previous = 1.0
    SessionControls.toggleMute(volume: &volume, previous: &previous)
    #expect(volume == 0 && previous == 0.35)
    SessionControls.toggleMute(volume: &volume, previous: &previous)
    #expect(volume == 0.35)
    model.info = nil
    model.close()
  }

  @Test @MainActor func unavailableDiscChangesPreserveTheSession() async throws {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    var info = SessionInfo()
    info.duration = 150
    info.discTitles = ["title-1", "title-2"]
    info.discAngles = 2
    info.discTitle = "title-1"
    info.sidecars = ["show.srt"]
    model.info = info
    model.subtitleDelay = 100
    model.current = 60
    model.switchAngle(3)
    model.switchTitle("missing")
    #expect(model.audioTask == nil)
    model.switchAngle(2)
    await model.audioTask?.value
    #expect(!model.trackError.isEmpty && model.discAngle == 0)
    model.switchTitle("title-2")
    await model.audioTask?.value
    #expect(model.info?.discTitle == "title-1" && model.current == 60)
    var clip = Clip()
    clip.playable = true
    clip.id = "first"
    clip.episode = "1"
    var next = clip
    next.episode = "2"
    next.id = "second"
    let screen = PlayerScreen(
      client: client, clip: clip, episodes: [clip, next], mode: "auto", model: model)
    try await render(screen.options)
    model.info = nil
    model.close()
  }

  @Test @MainActor func offlineCaptionSelectionUsesLocalTextAndHandlesMissingBitmapPair()
    async throws
  {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let store = try DownloadStore(directory: directory)
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    var clip = Clip()
    clip.id = "local"
    clip.path = "local.mp4"
    let copy = try store.entry(client.address, clip: clip)
    var info = SessionInfo()
    info.session = "local"
    info.duration = 60
    info.sidecars = ["local.srt", "local.idx"]
    copy.playback = try info.serializedData()
    copy.size = 3
    copy.received = 3
    try Data([1, 2, 3]).write(to: copy.file(in: directory))
    let text = Data("1\n00:00:01,000 --> 00:00:04,000\n本机字幕\n\n".utf8)
    try text.write(to: store.sidecar(copy, index: 0))
    try Data([1, 2, 3]).write(to: store.sidecar(copy, index: 1))
    let local = try #require(
      OfflinePlayback(store: store, client: client, clip: clip, native: false))
    let model = PlayerModel(client: client, downloads: store)
    model.offline = local
    model.info = local.session
    model.current = 2
    model.subtitle = "1"
    defer { model.close() }
    #expect(try local.subtitleWindow(0).text(at: 2) == "本机字幕")
    let screen = PlayerScreen(client: client, clip: clip, episodes: [], mode: "auto", model: model)
    try await render(screen.captions)
    if let decoder = MPV(muted: true) {
      model.mpv = decoder
      model.subtitle = "2"
      try await render(screen.captions)
      #expect(throws: URLError.self) { try local.graphicFile(1, paired: true) }
    }
  }

  @Observable private final class PlaybackVisibility {
    var visible = true
  }

  @Test @MainActor func decoderFallbackRejectsInvalidSourceAndStopsRetryingSoftware() async {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    defer {
      model.info = nil
      model.close()
    }
    var info = SessionInfo()
    info.mode = "direct"
    info.url = "/untrusted"
    info.duration = 120
    model.info = info
    _ = model.pendingSeek.begin(40, prime: true)
    model.retryWithSoftware(info)
    #expect(!model.error.isEmpty)
    if model.mpv != nil {
      #expect(model.engine == "mpv" && !model.primingSeek)
      model.error = ""
      model.retryWithSoftware(info)
      #expect(!model.error.isEmpty)
    }
    let remux = PlayerModel(client: client, downloads: nil)
    defer {
      remux.info = nil
      remux.close()
    }
    info.mode = "remux"
    remux.info = info
    remux.retryWithSoftware(info)
    await remux.audioTask?.value
    #expect(!remux.error.isEmpty && !remux.switchingAudio)
    if remux.mpv != nil { #expect(remux.error == remux.trackError) }
  }

  @Test @MainActor func unavailableServiceFallsBackOnlyInAutomaticMode() async {
    let client = PlaybackClient(address: "http://127.0.0.1:1")
    let model = PlayerModel(client: client, downloads: nil)
    defer { model.close() }
    let clip = Clip()
    let preferences = TrackPreferences(clip, server: client.address)
    for mode in ["direct", "auto"] {
      do {
        _ = try await model.negotiate(clip, mode: mode, preferences: preferences)
        Issue.record("Unexpected session from unavailable service")
      } catch {
        if mode == "direct" { #expect(model.engine == "apple") }
        if model.mpv != nil { #expect(model.engine == "mpv") }
      }
    }
  }
#endif
