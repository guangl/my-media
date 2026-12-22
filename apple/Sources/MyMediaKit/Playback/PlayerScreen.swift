import AVKit
import MyMediaUI
import SwiftUI

#if os(iOS)
  import AVFoundation
  import UIKit
#endif

#if os(macOS)
  extension EnvironmentValues {
    @Entry var playerActive: Binding<Bool>?
  }
#endif

struct PlayerScreen: View {
  let onReturn: (() -> Void)?
  let client: PlaybackClient
  let episodes: [Clip]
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
  @State var phoneFooterHeight: CGFloat = 0
  @State var scrub = PlayerScrub()
  var dragging: Bool { scrub.dragging }
  @State var picture = PictureSettings()
  var repeatMode: String {
    guard let mode = player.info?.completionMode, !mode.isEmpty else { return "next" }
    return mode
  }
  @State var sleep: Date?
  @State var settings = false
  @State var playbackMenuOpen = false
  @State var desktopClearance: CGFloat = 0
  #if os(macOS)
    @Environment(\.playerActive) private var playerActive
    @State var fullscreen = false
    @State var playbackWindow: NSWindow?
    @State private var returning = false
    @State var displaySDR = false

    private func immersive(_ active: Bool) {
      guard fullscreen != active else { return }
      fullscreen = active
      interaction = Date()
      visible = true
    }
    @State private var initialFullscreen: Bool?
    @State private var changingFullscreen = false
    @State var hoveringControls = false
    @State var showingVolume = false
    @State var hoveringBack = false
    private func restoreWindow() {
      playerActive?.wrappedValue = false
      if let window = playbackWindow, let initialFullscreen {
        PlaybackWindowRestore.restore(
          window, initial: initialFullscreen, changing: changingFullscreen)
      }
      initialFullscreen = nil
      playbackWindow = nil
    }

    func returnFromPlayer() {
      guard !returning else { return }
      returning = true
      settings = false
      withAnimation(reduceMotion || !style.motion ? nil : .smooth(duration: 0.22)) {
        restoreWindow()
        if let onReturn { onReturn() } else { dismiss() }
      }
    }

    var keepControls: Bool {
      hoveringControls || hoveringBack || repositioning || showingVolume || playbackMenuOpen
    }
    @State var repositioning = false
    var showDesktopControls: Bool {
      (visible || dragging || repositioning) && player.scanDirection == 0 && !player.temporary
    }
  #else
    var keepControls: Bool { settings || playbackMenuOpen || choosingEpisode }
  #endif
  @State var revision = UUID()
  @State var locked = false
  @Environment(\.cinemaStyle) private var style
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
  @AppStorage("rewindSeconds") var rewind: Int?
  @AppStorage("skipSeconds") var skip = 10
  @AppStorage("resumeBack") var back = 0
  @AppStorage("forceStandardRange") var standardRange = false

  init(
    client: PlaybackClient, clip: Clip, episodes: [Clip], mode: String, model: PlayerModel? = nil,
    initialMark: PlaybackPoint? = nil, fromStart: Bool = false, playlistID: String = "",
    movieSet: Bool = false, exactVersion: Bool = false,
    onReturn: (() -> Void)? = nil, onPlaying: ((Clip) -> Void)? = nil
  ) {
    self.onReturn = onReturn
    self.client = client
    self.episodes = episodes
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
    if !locked && !dragging {
      if player.canUndoSkip {
        Button {
          player.undoSkip()
        } label: {
          skipLabel("撤销跳过")
        }
      } else if let title = player.skipMarker?.title {
        Button {
          player.skipCurrentMarker()
        } label: {
          skipLabel(title)
        }
      }
    }
  }

  private func skipLabel(_ title: String) -> some View {
    #if os(macOS)
      HStack(spacing: 7) {
        Text(title).font(.system(size: 13, weight: .semibold))
        Image(systemName: player.canUndoSkip ? "arrow.uturn.backward" : "forward.end.fill").font(
          .system(size: 11))
      }.padding(.horizontal, 15).frame(height: 36)
        .background(.white.opacity(0.94), in: Capsule()).foregroundStyle(.black)
        .shadow(color: .black.opacity(0.18), radius: 8, y: 2)
    #else
      Label(title, systemImage: player.canUndoSkip ? "arrow.uturn.backward" : "forward.end.fill")
        .padding(.horizontal, 16).frame(minHeight: 44)
        .background(.black.opacity(0.72), in: Capsule())
        .overlay(Capsule().stroke(.white.opacity(0.28)))
    #endif
  }

  var body: some View {
    #if os(macOS)
      let center = NotificationCenter.default
    #endif
    return Group {
      #if os(iOS)
        playbackSurface
          .background(PlaybackOrientation())
          .ignoresSafeArea().statusBarHidden().persistentSystemOverlays(.hidden)
      #else
        playbackSurface
      #endif
    }
    .background(.black)
    .background {
      if !locked && !settings && player.info != nil { playbackCommands }
    }
    #if os(iOS)
      .toolbar(.hidden, for: .tabBar)
      .toolbar(.hidden, for: .navigationBar)
    #else
      .onReceive(center.publisher(for: NSMenu.didBeginTrackingNotification)) { _ in
        if showDesktopControls { playbackMenuOpen = true }
      }
      .onReceive(center.publisher(for: NSMenu.didEndTrackingNotification)) { _ in
        playbackMenuOpen = false
      }
      .focusedSceneValue(
        \.mediaTransport,
        locked || settings
          ? nil
          : MacTransport(
            toggle: { player.pause(!player.paused) },
            skip: { player.seek(player.current + Double($0 * skip)) }, back: returnFromPlayer)
      )
      .background { if !locked && !settings { BackSwipe(back: returnFromPlayer) } }
      .modifier(
        DisplayAdaptation(
          window: playbackWindow, fullscreen: fullscreen, model: player, sdr: $displaySDR)
      )
      .navigationTitle("")
      .navigationBarBackButtonHidden(true)
      .toolbar(.hidden, for: .windowToolbar)
      .task {
        await Task.yield()
        guard !Task.isCancelled, !returning else { return }
        playerActive?.wrappedValue = true
        guard initialFullscreen == nil, let window = NSApp.keyWindow else { return }
        playbackWindow = window
        let active = window.styleMask.contains(.fullScreen)
        initialFullscreen = active
        immersive(active)
        if !active && UserDefaults.standard.bool(forKey: "startFullscreen") {
          changingFullscreen = true
          window.toggleFullScreen(nil)
        }
      }
      .onReceive(
        NotificationCenter.default.publisher(for: NSWindow.willEnterFullScreenNotification)
      ) { note in
        if let window = note.object as? NSWindow, window === playbackWindow {
          changingFullscreen = true
        }
      }
      .onReceive(NotificationCenter.default.publisher(for: NSWindow.didEnterFullScreenNotification))
      { note in
        if let window = note.object as? NSWindow, window === playbackWindow {
          changingFullscreen = false
          immersive(true)
        }
      }
      .onReceive(NotificationCenter.default.publisher(for: NSWindow.willExitFullScreenNotification))
      { note in
        if let window = note.object as? NSWindow, window === playbackWindow {
          changingFullscreen = true
        }
      }
      .onReceive(NotificationCenter.default.publisher(for: NSWindow.didExitFullScreenNotification))
      { note in
        if let window = note.object as? NSWindow, window === playbackWindow {
          changingFullscreen = false
          immersive(false)
        }
      }
      .onDisappear { restoreWindow() }
      .onChange(of: volume) { _, value in player.setVolume(value) }
    #endif
    .onChange(of: playbackMenuOpen) { _, _ in interaction = Date() }
    .onChange(of: choosingEpisode) { _, _ in interaction = Date() }
    .onChange(of: settings) { _, _ in interaction = Date() }
    .onChange(of: dragging) { _, _ in interaction = Date() }
    .sheet(isPresented: $choosingEpisode) {
      PlaybackQueueView(client: client, rows: queue, current: clip.id) { row in
        choosingEpisode = false
        if row.id != clip.id { select(row) }
      }
    }
    .sheet(isPresented: $settings) { options }
    .sheet(isPresented: $showDownloads) {
      if let store = DownloadStore.shared { DownloadsView(client: client, store: store) }
    }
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
      .onReceive(
        NotificationCenter.default.publisher(for: AVAudioSession.didBecomeInactiveNotification)
      ) { _ in player.pause(true) }
      .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.routeChangeNotification))
      { event in
        if let reason = event.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
          reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
        {
          player.pause(true)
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
      ) { _ in player.pause(true) }
    #else
      .onReceive(
        NotificationCenter.default.publisher(
          for: UIApplication.protectedDataWillBecomeUnavailableNotification)
      ) { _ in player.pause(true) }
    #endif
  }

}
