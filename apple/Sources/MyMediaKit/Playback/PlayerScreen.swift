import AVKit
import SwiftUI

#if os(iOS)
  import UIKit
#endif

#if os(macOS)
  extension EnvironmentValues {
    @Entry var playerColumns: Binding<NavigationSplitViewVisibility>? = nil
  }
#endif

// SwiftUI may build a navigation destination many times before presenting it.
// Only the state retained by the mounted screen should allocate a player.
@MainActor final class PlaybackSession {
  private let client: PlaybackClient
  private(set) var model: PlayerModel?

  init(client: PlaybackClient, model: PlayerModel? = nil) {
    self.client = client
    self.model = model
  }

  func resolve() -> PlayerModel {
    if let model { return model }
    let player = PlayerModel(client: client)
    model = player
    return player
  }
}

struct PlayerScreen: View {
  @AppStorage("forceSoftwareDecode") var forceSoftwareDecode = false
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
    @Environment(\.playerColumns) private var columns
    @State private var previousColumns: NavigationSplitViewVisibility?
    @State var fullscreen = false
    @State private var playbackWindow: NSWindow?

    private func immersive(_ active: Bool) {
      guard fullscreen != active else { return }
      fullscreen = active
      interaction = Date()
      visible = true
    }
    @State private var openedFullscreen = false
    @State var hoveringControls = false
    var keepControls: Bool { hoveringControls || repositioning }
    @State var repositioning = false
    private var showDesktopControls: Bool {
      (visible || dragging || repositioning) && player.scanDirection == 0 && !player.temporary
    }
  #else
    var keepControls: Bool { settings }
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
  @AppStorage("skipSeconds") var skip = 10
  @AppStorage("resumeBack") var back = 0
  @AppStorage("cacheMiB") var limit = 128
  @AppStorage("forceStandardRange") var standardRange = false
  @AppStorage("cacheMode") var cache = "memory"

  init(
    client: PlaybackClient, clip: Clip, episodes: [Clip], mode: String, model: PlayerModel? = nil,
    initialMark: PlaybackPoint? = nil, fromStart: Bool = false, playlistID: String = "",
    playMode: String = "next", movieSet: Bool = false, exactVersion: Bool = false,
    onPlaying: ((Clip) -> Void)? = nil
  ) {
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
        playbackSurface.ignoresSafeArea()
      #endif
    }
    .background(.black).preferredColorScheme(.dark)
    .background {
      if !locked && !settings && player.info != nil { playbackCommands }
    }
    #if os(iOS)
      .toolbar(.hidden, for: .tabBar)
      .toolbar(.hidden, for: .navigationBar)
    #else
      .navigationTitle("")
      .navigationBarBackButtonHidden(true)
      .toolbar(.hidden, for: .windowToolbar)
      .task {
        await Task.yield()
        guard !Task.isCancelled else { return }
        if previousColumns == nil { previousColumns = columns?.wrappedValue }
        columns?.wrappedValue = .detailOnly
        playbackWindow = NSApp.keyWindow
        immersive(playbackWindow?.styleMask.contains(.fullScreen) == true)
        guard !openedFullscreen, UserDefaults.standard.bool(forKey: "startFullscreen"),
          let window = NSApp.keyWindow, !window.styleMask.contains(.fullScreen)
        else { return }
        openedFullscreen = true
        window.toggleFullScreen(nil)
      }
      .onReceive(NotificationCenter.default.publisher(for: NSWindow.didEnterFullScreenNotification))
      { note in
        if let window = note.object as? NSWindow, window === playbackWindow { immersive(true) }
      }
      .onReceive(NotificationCenter.default.publisher(for: NSWindow.willExitFullScreenNotification))
      { note in
        if let window = note.object as? NSWindow, window === playbackWindow { immersive(false) }
      }
      .onDisappear {
        if let previousColumns { columns?.wrappedValue = previousColumns }
      }
    #endif
    .onChange(of: volume) { _, value in player.setVolume(value) }
    .onChange(of: settings) { _, _ in interaction = Date() }
    .onChange(of: dragging) { _, _ in interaction = Date() }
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
        .overlay(alignment: .bottom) {
          #if os(macOS)
            overlay.padding(.bottom, 94)
          #else
            overlay.padding(.bottom, 96)
          #endif
        }
        .contentShape(Rectangle())
        .modifier(
          PlaybackGestures(
            model: player, locked: locked, seconds: skip, volume: $volume,
            dimming: $dimming, visible: $visible, interaction: $interaction))
      #if os(macOS)
        let showChrome =
          showDesktopControls || player.info == nil || !player.error.isEmpty
        HStack(spacing: 12) {
          if showChrome {
            Button {
              dismiss()
            } label: {
              Image(systemName: "chevron.left").font(.system(size: 16, weight: .semibold))
                .frame(width: 36, height: 36).background(.black.opacity(0.35), in: Circle())
                .overlay(Circle().strokeBorder(.white.opacity(0.2)))
            }.accessibilityLabel("返回").help("返回")
            Text(clip.display).font(.system(size: 15, weight: .semibold))
              .lineLimit(1).truncationMode(.middle).shadow(color: .black.opacity(0.5), radius: 3)
          }
          Spacer(minLength: 8)
          skipAction.fixedSize()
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
        .frame(maxHeight: .infinity, alignment: .top)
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
      videoSurface
        .modifier(PictureEffect(settings: picture, player: player))
      captions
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
      Text("临时 " + player.actualSpeed.formatted() + "×").padding()
    }
  }

  #if os(macOS)
    func timeline(_ info: SessionInfo) -> some View {
      HStack {
        Text(Self.playbackTime(scrub.position(current: player.current)))
        PlayerRail(
          value: scrub.position(current: player.current), limit: max(1, info.duration),
          label: "播放进度", step: Double(skip), change: { scrub.move(to: $0) },
          commit: {
            if let destination = scrub.edit(false, current: player.current) {
              player.seek(destination)
            }
          })
        Text("−" + Self.playbackTime(info.duration - scrub.position(current: player.current)))
      }.font(.system(size: 12, weight: .medium).monospacedDigit())
        .task(id: dragging ? Int(scrub.target) : -1) {
          if let url = await scrub.previewURL(client: client, info: info) { scrub.preview = url }
        }
    }
  #endif

  static func playbackTime(_ seconds: Double) -> String {
    let time = clockText(seconds)
    return time.hasPrefix("0:") ? String(time.dropFirst(2)) : time
  }

  var speedMenu: some View {
    Menu {
      ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2], id: \.self) { rate in
        Button(rate.formatted() + "×") {
          sessionControls.rate = rate
          player.setRate(rate)
        }
      }
    } label: {
      Text(player.actualSpeed.formatted() + "×").frame(minWidth: 54, minHeight: 44)
    }
  }
  func transportLabel(_ info: SessionInfo) -> String {
    [playbackMode(info), info.reason, player.pending ? "进度待同步" : ""]
      .filter { !$0.isEmpty }.joined(separator: " · ")
  }

  func playbackMode(_ info: SessionInfo) -> String {
    ["direct": "原画直放", "remux": "仅换封装", "audio": "仅转音轨"][info.mode] ?? info.mode
  }

}

struct PlayerScrub {
  static func seconds(at x: CGFloat, width: CGFloat, duration: Double) -> Double {
    guard width > 0, duration > 0 else { return 0 }
    return min(1, max(0, x / width)) * duration
  }

  private(set) var dragging = false
  private(set) var target = 0.0
  var preview: URL?

  func position(current: Double) -> Double { dragging ? target : current }

  mutating func move(to value: Double) {
    target = value
    dragging = true
  }

  mutating func edit(_ active: Bool, current: Double) -> Double? {
    if active && !dragging { target = current }
    dragging = active
    if active { return nil }
    preview = nil
    return target
  }

  func previewURL(client: PlaybackClient, info: SessionInfo) async -> URL? {
    guard dragging, let url = try? client.mediaURL(info) else { return nil }
    do { try await Task.sleep(for: .milliseconds(140)) } catch { return nil }
    return url.deletingLastPathComponent().appending(path: "\(Int(target)).jpg")
  }

  @MainActor var feedback: some View {
    VStack {
      if let preview {
        AsyncImage(url: preview) { image in
          image.resizable().scaledToFit()
        } placeholder: {
          ProgressView()
        }.frame(width: 180, height: 102)
      }
      Text(clockText(target)).monospacedDigit()
    }.padding(8).background(.ultraThinMaterial, in: .rect(cornerRadius: 12))
  }
}

#if os(iOS)
  @MainActor public final class PlaybackAppDelegate: NSObject, UIApplicationDelegate {
    fileprivate static let playing = NSHashTable<UIWindowScene>.weakObjects()

    public func application(
      _ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?
    ) -> UIInterfaceOrientationMask {
      guard let scene = window?.windowScene, Self.playing.contains(scene) else {
        return .allButUpsideDown
      }
      return .landscape
    }
  }

  // System menus, sheets and AirPlay use the scene's orientation, not a view transform.
  private struct PlaybackOrientation: UIViewRepresentable {
    final class Anchor: UIView {
      private weak var scene: UIWindowScene?
      private var restore: UIInterfaceOrientationMask = .portrait

      override func didMoveToWindow() {
        super.didMoveToWindow()
        guard let window, let current = window.windowScene, current !== scene else { return }
        releaseScene()
        scene = current
        switch current.effectiveGeometry.interfaceOrientation {
        case .landscapeLeft: restore = .landscapeLeft
        case .landscapeRight: restore = .landscapeRight
        default: restore = .portrait
        }
        PlaybackAppDelegate.playing.add(current)
        window.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
        current.requestGeometryUpdate(.iOS(interfaceOrientations: .landscape))
      }

      func releaseScene() {
        guard let scene else { return }
        self.scene = nil
        PlaybackAppDelegate.playing.remove(scene)
        scene.keyWindow?.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: restore))
      }
    }

    func makeUIView(context: Context) -> Anchor { Anchor() }
    func updateUIView(_ view: Anchor, context: Context) {}
    static func dismantleUIView(_ view: Anchor, coordinator: ()) { view.releaseScene() }
  }
#endif
