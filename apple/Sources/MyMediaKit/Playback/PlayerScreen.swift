import AVKit
import MyMediaUI
import SwiftUI

#if os(iOS)
  import AVFoundation
  import UIKit
#endif

struct PlayerScreen: View {
  let client: PlaybackClient
  private let initialEpisodes: [Clip]
  let paged: Bool
  @State var nearby: [Clip]?
  var episodes: [Clip] { nearby ?? initialEpisodes }
  let mode: String
  let playlistID: String
  let movieSet: Bool
  let initialMark: PlaybackPoint?
  let exactVersion: Bool
  let onPlaying: ((Clip) -> Void)?
  @Environment(\.dismiss) var dismiss
  @State var pendingEpisode: Clip?
  @State private var unavailableEpisode = false
  @State var showDownloads = false
  @State var previousVolume = 1.0
  @State var sessionControls = SessionControls()
  @State var restartOnce: Bool
  @State var clip: Clip
  @State private var session: PlaybackSession
  var player: PlayerModel {
    get { session.resolve() }
    nonmutating set { session = PlaybackSession(client: client, model: newValue) }
  }
  @State var transportTap = PhoneTransportTap()
  @State var phoneFooterHeight: CGFloat = 0
  @State var scrub = PlayerScrub()
  var dragging: Bool { scrub.dragging }
  @State var picture = PictureSettings()
  var repeatMode: String {
    guard let mode = player.info?.completionMode, !mode.isEmpty else { return "next" }
    return mode
  }
  @State var sleep: Date?
  @State var timerMinutes: Int?
  @State var remainingEpisodes: Int?
  @State var autoNext: AutoNext?
  @State var showingEnd = false
  @State var resumeQueueID: UUID?
  @State var showingKeys = false
  @State var showingSpeed = false
  @State var loading = false
  @State var hoverTime: Double?
  @State var timeFormat = 0
  @State var compatibility = false
  @State var resumedAt: Double?
  @State var introTitle = false
  @State var reconnectPrompt = false
  @State var detachedID: UUID?
  @State var interruptedID: UUID?
  @AppStorage("queuePause") var queuePause = false
  @AppStorage("stayAtEnd") var stayAtEnd = false
  @AppStorage("skipSpecials") var skipSpecials = true
  @AppStorage("autoPIP") var autoPIP = true
  @State var playbackMenuOpen = false
  @State var desktopClearance: CGFloat = 0
  #if os(macOS)
    @State private var pointer = PlayerPointer()
    @State var fullscreen = false
    @Environment(\.playbackPresentation) private var presentation
    var playbackWindow: NSWindow? { presentation?.window }
    @State private var returning = false
    @State var displaySDR = false

    private func immersive(_ active: Bool) {
      guard fullscreen != active else { return }
      fullscreen = active
      pointer.update(window: nil, point: .zero, down: false)
      interaction = Date()
      visible = true
    }
    @State var hoveringControls = false
    @State var hoveringBack = false

    func toggleFullscreen() {
      presentation?.toggleFullscreen()
    }

    func returnFromPlayer() {
      guard !returning, let playbackWindow else { return }
      returning = true
      playbackWindow.close()
    }

    var keepControls: Bool {
      pointer.isOverControl || hoveringControls || hoveringBack || repositioning
        || playbackMenuOpen || choosingEpisode || showingKeys || showingSpeed || phonePanel != nil
    }
    @State var repositioning = false
    var showDesktopControls: Bool {
      autoNext == nil && !showingEnd
        && (visible || dragging || repositioning || desktopPanel != nil)
        && player.scanDirection == 0 && !player.temporary
    }
  #else
    @State var choosingRoute = false
    @State private var pressingControl = false
    var keepControls: Bool {
      choosingEpisode || choosingRoute || pressingControl || phonePanel != nil
        || showingSpeed
    }
  #endif
  @State var revision = UUID()
  @State var locked = false
  @Environment(\.accessibilityReduceMotion) var reduceMotion
  @State var visible = true
  @State var interaction = Date()
  @State var volume = 1.0
  @State var dimming = 0.0
  @AppStorage("pauseKey") var pauseKey = " "
  @AppStorage("previousKey") var previousKey = "p"
  @AppStorage("nextKey") var nextKey = "n"
  @AppStorage("backKey") var backKey = "j"
  @AppStorage("forwardKey") var forwardKey = "l"
  @Environment(\.scenePhase) var phase
  @State var choosingEpisode = false
  @State var phonePanel: PhonePanel?
  @State var restoredRate: Double?
  @AppStorage("rewindSeconds") var rewind: Int?
  @AppStorage("skipSeconds") var skip = 10
  @AppStorage("resumeBack") var back = 0
  @AppStorage("forceStandardRange") var standardRange = false

  init(
    client: PlaybackClient, clip: Clip, episodes: [Clip], mode: String, model: PlayerModel? = nil,
    initialMark: PlaybackPoint? = nil, fromStart: Bool = false, playlistID: String = "",
    movieSet: Bool = false, exactVersion: Bool = false, paged: Bool = false,
    onPlaying: ((Clip) -> Void)? = nil
  ) {
    self.client = client
    initialEpisodes = episodes
    self.paged = paged
    self.mode = mode
    self.playlistID = playlistID
    self.movieSet = movieSet
    self.exactVersion = exactVersion || initialMark != nil
    self.onPlaying = onPlaying
    self.initialMark = initialMark
    _restartOnce = State(initialValue: fromStart)
    let local =
      self.exactVersion ? nil : DownloadStore.shared?.preferredLocal(client.address, for: clip)
    _clip = State(initialValue: local ?? clip)
    _session = State(initialValue: PlaybackSession(client: client, model: model))
  }
}

extension PlayerScreen {
  @ViewBuilder var skipAction: some View {
    if !locked && !dragging && !playerPanelPresented {
      if let title = player.skipMarker?.title, player.jumpOrigin != nil {
        PlayerActionButton(title, icon: "forward.end.fill") { player.skipCurrentMarker() }
      } else if player.canUndoSkip {
        PlayerActionButton(
          player.jumpOrigin == nil ? "撤销跳过" : "撤销跳转", icon: "arrow.uturn.backward"
        ) { player.undoSkip() }
      } else if let title = player.skipMarker?.title {
        PlayerActionButton(title, icon: "forward.end.fill") { player.skipCurrentMarker() }
      } else if visible, clip.supportsEpisodeSkips, !player.ended, player.error.isEmpty,
        player.reviewAt == nil, let info = player.info
      {
        let chapters = info.chapters.map(\.seconds)
        if let end = player.skips.manualOpening(
          at: player.current, duration: info.duration, chapters: chapters)
        {
          let seconds = Int(ceil(end - player.current))
          PlayerActionButton("跳过片头 · \(seconds) 秒", icon: "forward.end.fill") {
            player.skips.markOpeningSkipped()
            player.seek(end, fromMarker: true)
          }
        } else if let end = player.skips.manualEnding(
          at: player.current, duration: info.duration, chapters: chapters)
        {
          PlayerActionButton("跳过片尾", icon: "forward.end.fill") {
            player.seek(end, fromMarker: true)
          }
        }
      }
    }
  }

  var body: some View {
    #if os(macOS)
      let center = NotificationCenter.default
    #endif
    return Group {
      #if os(iOS)
        PhonePlaybackCanvas { playbackSurface }
          .allowsHitTesting(!playerPanelPresented)
          .onPreferenceChange(PhoneControlPressed.self) { pressed in
            pressingControl = pressed
            interaction = Date()
          }
          .onChange(of: player.paused) { _, paused in
            if paused && !locked { visible = true }
            interaction = Date()
          }
          .statusBarHidden().persistentSystemOverlays(.hidden)
      #else
        playbackSurface
          .allowsHitTesting(autoNext == nil && !showingEnd)
          .environment(\.playerPointer, pointer)
          .onContinuousHover { phase in
            if case .ended = phase {
              pointer.update(window: nil, point: .zero, down: false)
              if !player.paused && !dragging && !playbackMenuOpen && desktopPanel == nil {
                visible = false
              }
            }
          }
          .onChange(of: player.paused) { _, paused in
            if paused { visible = true }
            interaction = Date()
          }
          .onChange(of: visible) { _, shown in
            if !shown && !player.paused && playbackWindow?.isKeyWindow == true {
              NSCursor.setHiddenUntilMouseMoves(true)
            }
          }
      #endif
    }
    .overlay { playbackNotices }
    .onChange(of: phonePanel) { _, _ in interaction = Date() }
    #if os(iOS)
      .overlay { phoneOptions }
      .overlay(alignment: .trailing) { episodeDrawer }
    #else
      .onChange(of: desktopPanel) { _, _ in
        visible = true
        interaction = Date()
      }
    #endif
    .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: choosingEpisode)
    .modifier(PlaybackInterruptions(screen: self))
    .background(.black)
    .background {
      if !locked && player.info != nil { playbackCommands }
    }
    #if os(iOS)
      .toolbar(.hidden, for: .tabBar)
      .toolbar(.hidden, for: .navigationBar)
    #else
      .onReceive(center.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
        guard let window = note.object as? NSWindow, window === playbackWindow else { return }
        interaction = Date()
        visible = true
      }
      .onReceive(center.publisher(for: NSMenu.didBeginTrackingNotification)) { _ in
        if showDesktopControls { playbackMenuOpen = true }
      }
      .onReceive(center.publisher(for: NSMenu.didEndTrackingNotification)) { _ in
        playbackMenuOpen = false
      }
      .focusedSceneValue(
        \.mediaTransport,
        locked
          ? nil
          : MacTransport(
            toggle: { player.pause(!player.paused) },
            skip: { player.skipBy($0 * skip) }, back: returnFromPlayer)
      )
      .mediaSheet(isPresented: $showingKeys) { keyGuide }
      .modifier(
        DisplayAdaptation(
          window: playbackWindow, fullscreen: fullscreen, model: player, sdr: $displaySDR)
      )
      .onAppear { immersive(playbackWindow?.styleMask.contains(.fullScreen) == true) }
      .onReceive(NotificationCenter.default.publisher(for: NSWindow.didEnterFullScreenNotification))
      { note in
        if let window = note.object as? NSWindow, window === playbackWindow {
          immersive(true)
        }
      }
      .onReceive(NotificationCenter.default.publisher(for: NSWindow.didExitFullScreenNotification))
      { note in
        if let window = note.object as? NSWindow, window === playbackWindow {
          immersive(false)
        }
      }
      .onChange(of: volume) { _, value in
        player.setVolume(value)
        player.notify("音量 " + value.formatted(.percent.precision(.fractionLength(0))))
      }
    #endif
    .onReceive(
      NotificationCenter.default.publisher(
        for: AVPlayer.rateDidChangeNotification, object: player.native
      )
      .receive(on: DispatchQueue.main)
    ) { event in
      player.handleSystemRateChange(
        event, inPictureInPicture: player.floating?.isPictureInPictureActive == true)
    }
    .onChange(of: player.ended) { _, ended in
      if ended { hoverTime = nil }
    }
    .onChange(of: playbackMenuOpen) { _, _ in interaction = Date() }
    .onChange(of: choosingEpisode) { _, open in
      interaction = Date()
      if open {
        autoNext = nil
        if queuePause && !player.paused {
          resumeQueueID = revision
          player.pause(true)
        }
      } else {
        if resumeQueueID == revision && !player.ended { player.pause(false) }
        resumeQueueID = nil
      }
    }
    .onChange(of: showingSpeed) { _, _ in interaction = Date() }
    .onChange(of: dragging) { _, active in
      if active { autoNext = nil }
      interaction = Date()
    }
    .mediaSheet(isPresented: $showDownloads) {
      if let store = DownloadStore.shared { DownloadsView(client: client, store: store) }
    }
    .task(id: clip.id) { await loadNeighbors() }
    .task(id: pendingEpisode?.id) {
      guard let row = pendingEpisode else { return }
      let status = try? await StatusClient.fetch(client.address)
      guard !Task.isCancelled, pendingEpisode?.id == row.id else { return }
      pendingEpisode = nil
      if status?.database == "connected" {
        switchTo(row)
      } else {
        unavailableEpisode = true
      }
    }
    .alert("该分集尚未下载，家庭媒体库暂不可用", isPresented: $unavailableEpisode) {
      if DownloadStore.shared != nil { Button("查看下载") { showDownloads = true } }
      Button("好", role: .cancel) {}
    }
    .alert("耳机已连接，继续播放？", isPresented: $reconnectPrompt) {
      Button("继续播放") { player.pause(false) }
      Button("取消", role: .cancel) {}
    }
    .task(id: revision) { await run(player) }
    .onDisappear {
      player.close()
      CatalogPreviewStore.shared.invalidate(client.address)
    }
    #if os(iOS)
      .onReceive(
        NotificationCenter.default.publisher(for: UIApplication.didReceiveMemoryWarningNotification)
      ) { _ in
        player.endPreload()
      }
      .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.routeChangeNotification))
      { event in
        guard let reason = event.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt else {
          return
        }
        if reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue {
          headphonesChanged(false)
        } else if reason == AVAudioSession.RouteChangeReason.newDeviceAvailable.rawValue,
          detachedID == revision, player.paused,
          AVAudioSession.sharedInstance().currentRoute.outputs.contains(where: {
            [.bluetoothA2DP, .bluetoothHFP, .bluetoothLE, .headphones].contains($0.portType)
          })
        {
          headphonesChanged(true)
        }
      }
      .onChange(of: phase) { _, value in
        if value == .background && !UIApplication.shared.isProtectedDataAvailable {
          player.pause(true)
        }
      }
    #endif
    #if os(macOS)
      .onReceive(
        DistributedNotificationCenter.default().publisher(
          for: Notification.Name("com.apple.screenIsLocked"))
      ) { _ in
        autoNext = nil
        player.pause(true)
      }
    #else
      .onReceive(
        NotificationCenter.default.publisher(
          for: UIApplication.protectedDataWillBecomeUnavailableNotification)
      ) { _ in
        autoNext = nil
        player.pause(true)
      }
    #endif
  }

}
