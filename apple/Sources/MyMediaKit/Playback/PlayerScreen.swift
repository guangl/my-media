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
  @AppStorage("forceSoftwareDecode") var forceSoftwareDecode = false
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
  @State private var showDownloads = false
  @State var previousVolume = 1.0
  @State var sessionControls = SessionControls()
  @State var restartOnce: Bool
  @State var clip: Clip
  @State private var session: PlaybackSession
  var player: PlayerModel {
    get { session.resolve() }
    nonmutating set { session = PlaybackSession(client: client, model: newValue) }
  }
  @State var scrub = PlayerScrub()
  var dragging: Bool { scrub.dragging }
  @State var picture = PictureSettings()
  @State var repeatMode = "next"
  @State var sleep: Date?
  @State var settings = false
  #if os(macOS)
    @Environment(\.playerActive) private var playerActive
    @State var fullscreen = false
    @State var playbackWindow: NSWindow?
    @State private var returning = false
    @State private var displaySDR = false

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
    @State private var hoveringBack = false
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

    var keepControls: Bool { hoveringControls || hoveringBack || repositioning || showingVolume }
    @State var repositioning = false
    private var showDesktopControls: Bool {
      (visible || dragging || repositioning) && player.scanDirection == 0 && !player.temporary
    }
  #else
    var keepControls: Bool { settings }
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
    playMode: String = "next", movieSet: Bool = false, exactVersion: Bool = false,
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
    let autoNext = UserDefaults.standard.object(forKey: "autoNext") as? Bool ?? true
    _repeatMode = State(initialValue: !autoNext && playMode == "next" ? "stop" : playMode)
    self.initialMark = initialMark
    _restartOnce = State(initialValue: fromStart)
    let local =
      self.exactVersion ? nil : DownloadStore.shared?.preferredLocal(client.address, for: clip)
    _clip = State(initialValue: local ?? clip)
    _session = State(initialValue: PlaybackSession(client: client, model: model))
  }

}

extension PlayerScreen {
  @ViewBuilder private var skipAction: some View {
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
    Group {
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
    #endif
    .onChange(of: volume) { _, value in player.setVolume(value) }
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
    .onDisappear { player.close() }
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

extension PlayerScreen {
  private var playbackSurface: some View {
    ZStack {
      screen
        .overlay(alignment: dragging ? .bottom : .top) {
          overlay.padding(dragging ? .bottom : .top, dragging ? 96 : 20)
            .allowsHitTesting(false)
        }
        .contentShape(Rectangle())
        .modifier(
          PlaybackGestures(
            model: player, locked: locked, seconds: skip, backward: rewind, volume: $volume,
            dimming: $dimming, visible: $visible, interaction: $interaction))
      #if os(macOS)
        let showChrome =
          (!locked && showDesktopControls) || player.info == nil || !player.error.isEmpty
        HStack(spacing: 12) {
          if showChrome {
            MediaReturnButton { returnFromPlayer() }
              .frame(width: 84, height: 40)
              .background(.black.opacity(hoveringBack ? 0.84 : 0.54), in: Capsule())
              .overlay(
                Capsule().strokeBorder(.white.opacity(hoveringBack ? 0.6 : 0.24)).allowsHitTesting(
                  false)
              )
              .overlay {
                Label("返回", systemImage: "chevron.backward")
                  .font(.system(size: 14, weight: .semibold))
                  .labelStyle(.titleAndIcon).foregroundStyle(.white)
                  .allowsHitTesting(false).accessibilityHidden(true)
              }
              .help("返回")
              .onHover {
                hoveringBack = $0
                interaction = Date()
              }
              .onDisappear { hoveringBack = false }
            Text(clip.display).font(.system(size: 15, weight: .semibold))
              .lineLimit(1).truncationMode(.middle).shadow(color: .black.opacity(0.5), radius: 3)
          }
          Spacer(minLength: 8)
          if showChrome {
            TimelineView(.everyMinute) { clock in
              Text(clock.date, style: .time).monospacedDigit().fixedSize()
            }
          }
          if showChrome, let info = player.info, !player.paused, info.duration > player.current {
            let seconds = (info.duration - player.current) / max(0.1, player.actualSpeed)
            ViewThatFits(in: .horizontal) {
              Text(
                "预计 \(Date().addingTimeInterval(seconds).formatted(date: .omitted, time: .shortened)) 结束"
              )
              .font(.caption).monospacedDigit().fixedSize()
              Color.clear.frame(width: 0, height: 0)
            }
          }
          skipAction.fixedSize()
          if (showChrome || (locked && visible)) && player.info != nil && player.error.isEmpty {
            Button {
              locked.toggle()
              visible = true
              interaction = Date()
            } label: {
              Image(systemName: locked ? "lock.fill" : "lock.open")
                .frame(width: 34, height: 34).background(.black.opacity(0.5), in: Circle())
            }.help(locked ? "解锁控件" : "锁定控件")
              .accessibilityLabel(locked ? "解锁控件" : "锁定控件")
          }
        }
        .buttonStyle(.plain).foregroundStyle(.white)
        .padding(.horizontal, 22).padding(.top, 18).padding(.bottom, 34)
        .background {
          if showChrome {
            LinearGradient(
              colors: [.black.opacity(0.65), .clear], startPoint: .top, endPoint: .bottom
            )
            .allowsHitTesting(false)
          }
        }
        .frame(maxHeight: .infinity, alignment: .top).zIndex(2)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: showChrome)
      #else
        skipAction.buttonStyle(.plain).foregroundStyle(.white)
          .padding(.top, 166).padding(.trailing, 60)
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
      #endif
      #if os(macOS)
        if let info = player.info, !locked && showDesktopControls {
          desktopControls(info)
        }
      #endif
      #if os(iOS)
        phoneControls.animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: visible)
      #endif
    }
  }

  @ViewBuilder var screen: some View {
    ZStack {
      Color.black
      #if os(macOS)
        let limitRange = standardRange || displaySDR
      #else
        let limitRange = standardRange
      #endif
      VideoSurface(player: player, standardRange: limitRange, revision: revision)
        .modifier(PictureEffect(settings: picture, player: player))
      captions
        .onPreferenceChange(PlayingCaption.self) { player.pipCaption = $0 }
      if !player.error.isEmpty {
        VStack {
          Text(player.error)
          Button("重新连接") { select(clip) }
          if let store = DownloadStore.shared {
            if let alternate = store.preferredLocal(client.address, for: clip),
              alternate.id != clip.id
            {
              Button("播放同剪辑本机副本") { select(alternate) }
            } else {
              Button("查看下载") { showDownloads = true }
            }
          }
        }
      } else if player.info == nil || player.waiting {
        ProgressView(player.waiting ? "缓冲中，正在恢复播放" : "正在打开影片")
      }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  @ViewBuilder var overlay: some View {
    if dragging {
      scrub.feedback
    } else if player.scanDirection != 0 {
      Label(
        player.scanDirection < 0 ? "2× 快退" : "2× 快进",
        systemImage: player.scanDirection < 0 ? "backward.fill" : "forward.fill"
      )
      .padding(12).background(.black.opacity(0.7), in: Capsule()).foregroundStyle(.white)
    } else if player.temporary {
      Text("临时 " + player.actualSpeed.formatted() + "×")
        .padding(12).background(.black.opacity(0.7), in: Capsule()).foregroundStyle(.white)
    }
  }
}
