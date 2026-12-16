import AVKit
import SwiftUI

struct PlayerScreen: View {
  @AppStorage("forceSoftwareDecode") var forceSoftwareDecode = false
  let client: PlaybackClient
  let episodes: [Clip]
  let mode: String
  let playlistID: String
  let movieSet: Bool
  let initialMark: VideoMark?
  let exactVersion: Bool
  let onPlaying: ((Clip) -> Void)?
  @Environment(\.dismiss) var dismiss
  @State var quickEpisodes = false
  @State var pendingEpisode: Clip?
  @State private var unavailableEpisode = false
  @State private var showDownloads = false
  @State var previousVolume = 1.0
  @State var sessionControls = SessionControls()
  @State var restartOnce: Bool
  @State var clip: Clip
  @State var player: PlayerModel
  @State var scrub = PlayerScrub()
  var dragging: Bool { scrub.dragging }
  @State var picture = PictureSettings()
  @State var repeatMode = "next"
  @State var sleep: Date?
  @State var settings = false
  @State var controlPanel = false
  #if os(macOS)
    @State var panel: PlaybackPanel?
    @State private var openedFullscreen = false
    @State var hoveringControls = false
    var keepControls: Bool { hoveringControls || panel != nil }
  #else
    var keepControls: Bool { controlPanel }
  #endif
  @State var revision = UUID()
  @State var locked = false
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
    initialMark: VideoMark? = nil, fromStart: Bool = false, playlistID: String = "",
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
    _player = State(initialValue: model ?? PlayerModel(client: client))
  }

  private var pickerEpisodes: [Clip] {
    guard !episodes.contains(where: { $0.id == clip.id }) else { return episodes }
    return episodes + [clip]
  }

  var body: some View {
    Group {
      #if os(iOS)
        GeometryReader { proxy in
          let portrait = proxy.size.height > proxy.size.width
          playbackSurface
            .frame(
              width: max(proxy.size.width, proxy.size.height),
              height: min(proxy.size.width, proxy.size.height)
            )
            .rotationEffect(.degrees(portrait ? 90 : 0))
            .position(x: proxy.size.width / 2, y: proxy.size.height / 2)
        }.ignoresSafeArea().statusBarHidden().persistentSystemOverlays(.hidden)
      #else
        playbackSurface
      #endif
    }
    .background(.black).preferredColorScheme(.dark)
    .background {
      if !locked && !settings && !quickEpisodes && player.info != nil { playbackCommands }
    }
    #if os(iOS)
      .toolbar(.hidden, for: .tabBar)
      .toolbar(.hidden, for: .navigationBar)
    #else
      .navigationTitle(clip.display)
      .toolbar {
        Button(locked ? "解锁" : "锁定", systemImage: locked ? "lock.fill" : "lock.open") {
          locked.toggle()
          interaction = Date()
          visible = true
        }
        Button("画中画", systemImage: "pip") { player.toggleWindow() }.disabled(
          locked || player.info == nil)
        if player.info == nil {
          Button("播放设置", systemImage: "slider.horizontal.3") { settings = true }.disabled(locked)
        }
        Button("切换全屏", systemImage: "arrow.up.left.and.arrow.down.right") {
          NSApp.keyWindow?.toggleFullScreen(nil)
        }.disabled(locked)
      }
      .onAppear {
        guard !openedFullscreen, UserDefaults.standard.bool(forKey: "startFullscreen"),
          let window = NSApp.keyWindow, !window.styleMask.contains(.fullScreen)
        else { return }
        openedFullscreen = true
        window.toggleFullScreen(nil)
      }
      .onChange(of: locked) { _, _ in panel = nil }
      .onChange(of: panel) { _, _ in interaction = Date() }
      .onChange(of: revision) { _, _ in panel = nil }
    #endif
    .onChange(of: volume) { _, value in player.setVolume(value) }
    .onChange(of: settings) { _, _ in interaction = Date() }
    .onChange(of: dragging) { _, _ in interaction = Date() }
    .sheet(isPresented: $settings) { options }
    .sheet(isPresented: $showDownloads) {
      if let store = DownloadStore.shared { DownloadsView(client: client, store: store) }
    }
    .sheet(isPresented: $quickEpisodes) {
      QuickEpisodes(client: client, episodes: pickerEpisodes, current: clip, playing: true) { row in
        select(row)
      }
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
    .task(id: revision) { await player.marks.load(client, item: clip.id) }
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
      if !locked, !dragging, player.canUndoSkip || player.skipMarker?.title != nil {
        VStack {
          HStack {
            Spacer()
            if player.canUndoSkip {
              Button("撤销跳过") { player.undoSkip() }
            } else if let title = player.skipMarker?.title {
              Button(title) { player.skipCurrentMarker() }
            }
          }
          Spacer()
        }.buttonStyle(.plain).font(.headline).foregroundStyle(.white).shadow(radius: 3).padding()
          #if os(macOS)
            .padding(.top, 46)
            .padding(.trailing, panel == nil ? 0 : 430)
          #else
            .padding(.top, 150).padding(.trailing, 44)
          #endif
      }
      if let info = player.info, !locked && (visible || player.paused || dragging || keepControls) {
        #if os(macOS)
          desktopControls(info, showing: panel)
        #endif
      }
      #if os(iOS)
        phoneControls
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
    } else if player.temporary {
      Text("临时 " + player.actualSpeed.formatted() + "×").padding()
    }
  }

  func timeline(_ info: SessionInfo) -> some View {
    #if os(iOS)
      let layout = AnyLayout(VStackLayout(spacing: 0))
    #else
      let layout = AnyLayout(HStackLayout())
    #endif
    return layout {
      #if os(macOS)
        Text(Self.playbackTime(scrub.position(current: player.current)))
      #endif
      Slider(
        value: Binding(
          get: { scrub.position(current: player.current) },
          set: { scrub.move(to: $0) }), in: 0...max(1, info.duration)
      ) { active in
        if let destination = scrub.edit(active, current: player.current) {
          player.seek(destination)
        }
      }.accessibilityLabel("播放进度").overlay { markers(duration: info.duration) }
      #if os(iOS)
        HStack {
          Text(Self.playbackTime(scrub.position(current: player.current)))
          Spacer()
          Text("−" + Self.playbackTime(info.duration - (scrub.position(current: player.current))))
        }
      #else
        Text("−" + Self.playbackTime(info.duration - (scrub.position(current: player.current))))
      #endif
    }.font(.caption.monospacedDigit())
      .task(id: dragging ? Int(scrub.target) : -1) {
        if let url = await scrub.previewURL(client: client, info: info) { scrub.preview = url }
      }
  }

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
