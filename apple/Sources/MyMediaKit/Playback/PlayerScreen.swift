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
  @Environment(\.dismiss) private var dismiss
  @State private var quickEpisodes = false
  @State private var pendingEpisode: Clip?
  @State private var unavailableEpisode = false
  @State private var showDownloads = false
  @State private var previousVolume = 1.0
  @State private var temporaryRate: Double?
  @State var sessionTracks = [String: SessionTrack]()
  @State private var restartOnce: Bool
  @State var clip: Clip
  @State var player: PlayerModel
  @State var dragging = false
  @State var target = 0.0
  @State var picture = PictureSettings()
  @State var repeatMode = "next"
  @State var sleep: Date?
  @State var preview: URL?
  @State var settings = false
  #if os(macOS)
    @State private var panel: PlaybackPanel?
    @State private var openedFullscreen = false
    @State private var hoveringControls = false
    private var keepControls: Bool { hoveringControls || panel != nil }
  #else
    @State private var controlPanel = false
    private var keepControls: Bool { controlPanel }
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

  var queue: [Clip] {
    if movieSet || !playlistID.isEmpty { return episodes.filter(\.playable) }
    if let folder = clip.discFolder {
      return episodes.filter {
        $0.playable && $0.discFolder == folder && $0.season == clip.season && !$0.episode.isEmpty
      }
      .sorted { $0.path < $1.path }
    }
    var seen = Set<String>()
    return episodes.compactMap { row -> Clip? in
      guard row.playable, !row.episode.isEmpty else { return nil }
      let key = row.season + "-" + row.episode
      guard seen.insert(key).inserted else { return nil }
      return key == clip.season + "-" + clip.episode ? clip : row
    }
  }

  var canPickEpisode: Bool {
    !movieSet && playlistID.isEmpty && !clip.episode.isEmpty && episodes.count > 1
  }

  func neighbor(_ offset: Int) -> Clip? {
    let list = queue
    guard let index = list.firstIndex(where: { $0.id == clip.id }) else { return nil }
    let target = index + offset
    if list.indices.contains(target) {
      let next = list[target]
      if playlistID.isEmpty, !movieSet, clip.discFolder == nil, clip.season == next.season,
        let start = Int(clip.episode), let end = Int(next.episode),
        end.subtractingReportingOverflow(start).partialValue != offset
      {
        return nil
      }
      return next
    }
    return repeatMode == "loop" ? (offset > 0 ? list.first : list.last) : nil
  }

  func select(_ row: Clip) {
    quickEpisodes = false
    #if os(iOS)
      controlPanel = false
    #endif
    let local = exactVersion ? nil : DownloadStore.shared?.preferredLocal(client.address, for: row)
    let row = local ?? row
    pendingEpisode = nil
    if row.id != clip.id, player.offline != nil, !row.downloaded(on: client) {
      pendingEpisode = row
      return
    }
    switchTo(row)
  }

  private func switchTo(_ row: Clip) {
    let old = player
    player = old.take(row.id) ?? PlayerModel(client: client)
    old.close()
    clip = row
    revision = UUID()
    dragging = false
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
    } else if player.temporary {
      Text("临时 " + player.actualSpeed.formatted() + "×").padding()
    }
  }

  private func timeline(_ info: SessionInfo) -> some View {
    #if os(iOS)
      let layout = AnyLayout(VStackLayout(spacing: 0))
    #else
      let layout = AnyLayout(HStackLayout())
    #endif
    return layout {
      #if os(macOS)
        Text(Self.playbackTime(dragging ? target : player.current))
      #endif
      Slider(
        value: Binding(
          get: { dragging ? target : player.current },
          set: {
            target = $0
            dragging = true
          }), in: 0...max(1, info.duration)
      ) { active in
        if active && !dragging { target = player.current }
        dragging = active
        if !active {
          player.seek(target)
          preview = nil
        }
      }.accessibilityLabel("播放进度").overlay { markers(duration: info.duration) }
      #if os(iOS)
        HStack {
          Text(Self.playbackTime(dragging ? target : player.current))
          Spacer()
          Text("−" + Self.playbackTime(info.duration - (dragging ? target : player.current)))
        }
      #else
        Text("−" + Self.playbackTime(info.duration - (dragging ? target : player.current)))
      #endif
    }.font(.caption.monospacedDigit())
      .task(id: dragging ? Int(target) : -1) {
        guard dragging, let url = try? client.mediaURL(info) else { return }
        do { try await Task.sleep(for: .milliseconds(140)) } catch { return }
        preview = url.deletingLastPathComponent().appending(path: "\(Int(target)).jpg")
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
          temporaryRate = rate
          player.setRate(rate)
        }
      }
    } label: {
      Text(player.actualSpeed.formatted() + "×").frame(minWidth: 54, minHeight: 44)
    }
  }
  private func seekIcon(_ forward: Bool) -> some View {
    Image(systemName: forward ? "goforward" : "gobackward")
      .font(.system(size: 28)).overlay {
        Text(String(skip)).font(.system(size: 10, weight: .bold)).offset(y: 2)
      }
      .frame(width: 50, height: 50).background(.black.opacity(0.58), in: Circle())
      .accessibilityLabel((forward ? "前进" : "后退") + String(skip) + "秒")
  }

  func transportLabel(_ info: SessionInfo) -> String {
    [playbackMode(info), info.reason, player.pending ? "进度待同步" : ""]
      .filter { !$0.isEmpty }.joined(separator: " · ")
  }

  func playbackMode(_ info: SessionInfo) -> String {
    ["direct": "原画直放", "remux": "仅换封装", "audio": "仅转音轨"][info.mode] ?? info.mode
  }

}

extension PlayerScreen {
  private func applyInitialMark(_ model: PlayerModel) {
    if let mark = initialMark, mark.itemID == clip.id, model.info != nil {
      model.seekToBookmark(mark)
    }
  }

  private func rememberPlaylist(_ model: PlayerModel) {
    if !playlistID.isEmpty, model.info != nil, !Task.isCancelled {
      let item = clip.id
      var list = Playlist()
      list.id = playlistID
      Task { await ShelfStore.shared(client).change("play", list: list, item: item) }
    }
  }

  private func run(_ model: PlayerModel) async {
    model.limit = limit
    model.cache = cache
    if model.info == nil {
      let restart = restartOnce
      restartOnce = false
      await model.open(clip, mode: mode, fromStart: restart)
    }
    guard !Task.isCancelled, model === player else { return }
    if let rate = temporaryRate { model.setRate(rate) }
    if let info = model.info {
      for (kind, choice) in sessionTracks {
        if let value = choice.resolve(
          kind, info: info, offline: model.offline != nil, native: model.engine == "apple")
        {
          model.track(kind, value: value)
        }
      }
    }
    var reported = false
    var handledEnd = false
    rememberPlaylist(model)
    applyInitialMark(model)
    model.setVolume(volume)
    interaction = Date()
    var last = Date.distantPast
    while !Task.isCancelled {
      if visible && !keepControls && !dragging && !settings && !model.paused
        && Date().timeIntervalSince(interaction) > 5
      {
        visible = false
      }
      model.mpv?.automaticCrop = picture.automaticCrop
      model.drawWithoutDisplayLink()
      model.tick()
      if !reported && model.ready && !model.paused && model.error.isEmpty {
        reported = true
        onPlaying?(clip)
      }
      if let sleep, Date() >= sleep {
        model.pause(true)
        self.sleep = nil
      }
      if !model.ended { handledEnd = false }
      if model.ended && !quickEpisodes && pendingEpisode == nil && !handledEnd {
        handledEnd = true
        if repeatMode == "one" {
          model.pause(false)
        } else if repeatMode == "shuffle",
          let next = queue.filter({ $0.id != clip.id }).randomElement()
        {
          select(next)
          if model !== player { return }
        } else if ["next", "loop"].contains(repeatMode), let next = neighbor(1) {
          select(next)
          if model !== player { return }
        }
      }
      if Date().timeIntervalSince(last) > 1 {
        model.prefetch(["next", "loop"].contains(repeatMode) ? neighbor(1) : nil)
        last = Date()
      }
      do { try await Task.sleep(for: .milliseconds(model.paused ? 60 : 16)) } catch { return }
    }
  }
}

extension Clip {
  var discFolder: String? {
    let folder = URL(fileURLWithPath: path).deletingLastPathComponent().path
    let upper = folder.uppercased()
    guard upper.hasSuffix("/BDMV/STREAM") || upper.hasSuffix("/VIDEO_TS") else { return nil }
    return folder
  }
}

#if os(macOS)
  enum PlaybackPanel: String {
    case diagnostics = "播放诊断"
    case picture = "画面调整"
    case details = "影片资料"
    case bookmarks = "我的书签"
  }

  extension PlayerScreen {
    func desktopControls(_ info: SessionInfo, showing panel: PlaybackPanel?) -> some View {
      VStack(spacing: 8) {
        HStack {
          Text(clip.display).font(.headline).lineLimit(1)
          Spacer()
          Text(transportLabel(info)).font(.callout).foregroundStyle(.secondary).lineLimit(1)
        }.padding(.horizontal, 20).frame(height: 46).background(.black.opacity(0.8))
        if let panel {
          inspector(panel, info).padding(.trailing, 16)
            .frame(maxWidth: .infinity, alignment: .trailing)
        } else {
          Spacer(minLength: 0)
        }
        VStack(spacing: 2) {
          timeline(info).tint(Cinema.accent)
          ViewThatFits(in: .horizontal) {
            HStack(spacing: 14) {
              desktopTransport
              Spacer()
              if !player.paused {
                let end = Date().addingTimeInterval(
                  max(0, info.duration - player.current) / player.actualSpeed)
                Text("预计 " + end.formatted(date: .omitted, time: .shortened) + " 结束")
                  .font(.caption).monospacedDigit().foregroundStyle(.secondary)
              }
              desktopTools(info)
            }
            HStack {
              desktopTransport
              Spacer()
              desktopTools(info)
            }
            VStack {
              desktopTransport
              desktopTools(info)
            }
          }.buttonStyle(.plain).font(.system(size: 16))
        }.padding(.horizontal, 20).padding(.vertical, 8)
          .background(.black.opacity(0.86))
          .onHover {
            hoveringControls = $0
            interaction = Date()
          }
          .onDisappear { hoveringControls = false }
      }.foregroundStyle(.white)
    }

    private var desktopTransport: some View {
      HStack(spacing: 12) {
        if queue.count > 1 {
          Button(movieSet ? "上一部" : "上一集", systemImage: "backward.end") {
            if let row = neighbor(-1) { select(row) }
          }.disabled(neighbor(-1) == nil)
        }
        Button {
          player.seek(player.current - Double(skip))
        } label: {
          seekIcon(false).scaleEffect(0.72).frame(width: 30, height: 32)
        }
        Button(player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill")
        {
          player.pause(!player.paused)
        }.font(.title).frame(width: 30, height: 32)
        Button {
          player.seek(player.current + Double(skip))
        } label: {
          seekIcon(true).scaleEffect(0.72).frame(width: 30, height: 32)
        }
        if queue.count > 1 {
          Button(movieSet ? "下一部" : "下一集", systemImage: "forward.end") {
            if let row = neighbor(1) { select(row) }
          }.disabled(neighbor(1) == nil)
        }
        Button(
          volume == 0 ? "恢复音量" : "静音", systemImage: volume == 0 ? "speaker.slash" : "speaker.wave.2"
        ) {
          if volume == 0 {
            volume = previousVolume
          } else {
            previousVolume = volume
            volume = 0
          }
        }
        Slider(value: $volume, in: 0...1).frame(width: 86).tint(Cinema.accent).accessibilityLabel(
          "音量")
      }.labelStyle(.iconOnly)
    }

    private func desktopTools(_ info: SessionInfo) -> some View {
      HStack(spacing: 14) {
        speedMenu.fixedSize()
        Menu("选集", systemImage: "list.bullet") {
          if canPickEpisode { Button("快速选集") { quickEpisodes = true } }
          Button("上一帧") { player.step(-1) }
          Button("下一帧") { player.step(1) }
          if queue.count > 1 && !canPickEpisode {
            Section("播放列表") {
              ForEach(queue, id: \.id) { row in
                Button(row.display) { select(row) }.disabled(row.id == clip.id)
              }
            }
          }
        }
        panelButton(.bookmarks, "bookmark")
        if info.hasSubtitles {
          Menu("字幕", systemImage: "captions.bubble") {
            trackPicker(info, "subtitle", "字幕", "sid").pickerStyle(.inline)
          }
        }
        Menu("音轨", systemImage: "waveform") {
          trackPicker(info, "audio", "音轨", "aid").pickerStyle(.inline)
        }.disabled(player.switchingAudio)
        panelButton(.picture, "display")
        panelButton(.diagnostics, "waveform.path.ecg")
        Button("播放设置", systemImage: "ellipsis") {
          panel = nil
          settings = true
        }.help("播放设置")
      }.labelStyle(.iconOnly).menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
    }

    private func panelButton(_ target: PlaybackPanel, _ icon: String) -> some View {
      Button(target.rawValue, systemImage: icon) {
        panel = panel == target ? nil : target
      }.foregroundStyle(panel == target ? Cinema.accent : .white).help(target.rawValue)
    }

    private func inspector(_ target: PlaybackPanel, _ info: SessionInfo) -> some View {
      VStack(alignment: .leading, spacing: 10) {
        HStack {
          Text(target.rawValue).font(.title3.bold())
          Spacer()
          Button("关闭", systemImage: "xmark") { panel = nil }
            .buttonStyle(.plain).labelStyle(.iconOnly)
        }
        if target == .diagnostics {
          ScrollView {
            VStack(alignment: .leading, spacing: 10) {
              Text(clip.technical).foregroundStyle(.secondary)
              diagnosticRow("播放方式", playbackMode(info))
              if !info.reason.isEmpty { diagnosticRow("选择原因", info.reason) }
              diagnosticRow("播放引擎", player.engine == "mpv" ? "libmpv" : "AVPlayer")
              if info.bitrate > 0 {
                diagnosticRow("原片码率", String(format: "%.1f Mbps", info.bitrate / 1e6))
              }
              if player.offline == nil {
                diagnosticRow("传输速度", String(format: "%.1f Mbps", player.throughput / 1e6))
                diagnosticRow("协商耗时", String(format: "%.0f ms", player.latency))
              }
              diagnosticRow("已缓冲", String(format: "%.1f 秒", player.buffer))
              PlaybackMetrics(player: player, info: info)
              Divider()
              PlaybackDiagnostics(player: player, info: info)
              Button("查看影片资料") { panel = .details }
            }.monospacedDigit().textSelection(.enabled)
          }
        } else {
          Form {
            switch target {
            case .picture: PictureControls(settings: $picture, player: player)
            case .bookmarks: bookmarkOptions
            case .details:
              Text(clip.display)
              Text(clip.technical)
              ClipInfo(item: clip)
              Button("返回播放诊断") { panel = .diagnostics }
            case .diagnostics: EmptyView()
            }
          }.formStyle(.grouped).scrollContentBackground(.hidden)
        }
      }.padding(18).frame(width: target == .diagnostics ? 316 : 410)
        .background(Color(white: 0.13).opacity(0.97), in: .rect(cornerRadius: 16))
    }

    private func diagnosticRow(_ name: String, _ value: String) -> some View {
      VStack(spacing: 8) {
        Divider()
        HStack(alignment: .firstTextBaseline) {
          Text(name).foregroundStyle(.secondary).fixedSize()
          Spacer()
          Text(value).multilineTextAlignment(.trailing)
        }
      }
    }
  }
#endif

#if os(iOS)
  extension PlayerScreen {
    @ViewBuilder private var phoneControls: some View {
      if locked || visible || player.paused || dragging || keepControls || player.info == nil {
        VStack {
          HStack {
            Button("关闭", systemImage: "xmark") { dismiss() }
              .frame(width: 44, height: 44).background(.ultraThinMaterial, in: Circle())
            HStack(spacing: 0) {
              if !locked {
                Menu("画面比例", systemImage: "rectangle") {
                  Button(picture.fill ? "适应屏幕" : "填充屏幕") { picture.fill.toggle() }
                  Button("画中画", systemImage: "pip") { player.toggleWindow() }.disabled(
                    player.info == nil)
                }.frame(width: 44, height: 44)
              }
              Button(locked ? "解锁" : "锁定", systemImage: locked ? "lock.fill" : "lock.open") {
                locked.toggle()
                visible = true
                interaction = Date()
              }.frame(width: 44, height: 44)
            }.background(.ultraThinMaterial, in: Capsule())
            Spacer()
            if !locked {
              HStack {
                Text(volume.formatted(.percent.precision(.fractionLength(0)))).font(
                  .callout.monospacedDigit())
                Slider(value: $volume, in: 0...1).frame(width: 100).accessibilityLabel("音量")
                Button(
                  volume == 0 ? "恢复音量" : "静音",
                  systemImage: volume == 0 ? "speaker.slash" : "speaker.wave.2.fill"
                ) {
                  if volume == 0 {
                    volume = previousVolume
                  } else {
                    previousVolume = volume
                    volume = 0
                  }
                }.frame(width: 40, height: 44)
              }.padding(.leading, 14).background(.ultraThinMaterial, in: Capsule())
            }
          }.labelStyle(.iconOnly)
          Spacer()
          if !locked, let info = player.info {
            HStack {
              VStack(alignment: .leading, spacing: 5) {
                if !clip.episode.isEmpty {
                  let season = clip.season.isEmpty ? "" : "第 " + clip.season + " 季"
                  Text(
                    [season, "第 " + clip.episode + " 集", clip.detail("episodeTitle")].filter {
                      !$0.isEmpty
                    }.joined(separator: " · ")
                  ).font(.caption.bold())
                }
                Text(clip.series.isEmpty ? clip.title : clip.series).font(.headline)
              }.lineLimit(1).shadow(radius: 4)
              Spacer()
              HStack(spacing: 0) {
                Button("播放控制", systemImage: "gearshape") { controlPanel = true }.frame(
                  width: 44, height: 44)
                Button("添加书签", systemImage: "bookmark") { addBookmark(player) }.disabled(
                  player.marks.saving
                ).frame(width: 44, height: 44)
                if canPickEpisode {
                  Button("快速选集", systemImage: "list.bullet") { quickEpisodes = true }.frame(
                    width: 44, height: 44)
                }
              }.labelStyle(.iconOnly).background(.ultraThinMaterial, in: Capsule())
            }
            timeline(info)
          }
        }.padding(.horizontal, 54).padding(.vertical, 18).buttonStyle(.plain).tint(.white)
          .foregroundStyle(.white)
        if !locked && !dragging && player.info != nil && !player.waiting && player.error.isEmpty {
          let previous = neighbor(-1)
          let next = neighbor(1)
          HStack(spacing: 30) {
            Button("上一集", systemImage: "backward.end.fill") {
              if let previous { select(previous) }
            }.frame(width: 44, height: 44).opacity(previous == nil ? 0 : 1).disabled(
              previous == nil)
            Button(
              player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill"
            ) {
              player.pause(!player.paused)
            }.font(.largeTitle).frame(width: 56, height: 56)
            Button("下一集", systemImage: "forward.end.fill") {
              if let next { select(next) }
            }.frame(width: 44, height: 44).opacity(next == nil ? 0 : 1).disabled(
              next == nil)
          }.buttonStyle(.plain).labelStyle(.iconOnly).foregroundStyle(.white).shadow(radius: 3)
        }
        if controlPanel, let info = player.info {
          Color.black.opacity(0.5).onTapGesture { controlPanel = false }
          phonePanel(info).padding(12).frame(
            maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        }
      }
    }

    private func phonePanel(_ info: SessionInfo) -> some View {
      VStack(alignment: .leading, spacing: 8) {
        HStack {
          Text("播放控制").font(.title3.bold())
          Spacer()
          Button("关闭", systemImage: "xmark") { controlPanel = false }.labelStyle(.iconOnly)
            .frame(width: 40, height: 40).background(.thinMaterial, in: Circle())
        }
        ScrollView {
          VStack(spacing: 8) {
            HStack {
              speedMenu
              Menu("字幕", systemImage: "captions.bubble") {
                trackPicker(info, "subtitle", "字幕", "sid").pickerStyle(.inline)
              }.disabled(!info.hasSubtitles)
              Menu("音轨", systemImage: "waveform") {
                trackPicker(info, "audio", "音轨", "aid").pickerStyle(.inline)
              }.disabled(player.switchingAudio)
            }.buttonStyle(.bordered)
            if !player.trackError.isEmpty { Text(player.trackError).foregroundStyle(.red) }
            Menu {
              ForEach(player.marks.rows, id: \.id) { mark in
                Button(Self.playbackTime(mark.start) + " " + mark.name) {
                  player.seekToBookmark(mark)
                  controlPanel = false
                }
              }
              Button("管理书签与片段") { settings = true }
            } label: {
              panelRow("我的书签", "bookmark")
            }
            Divider()
            Menu {
              ForEach([15, 30, 45, 60], id: \.self) { minutes in
                Button("\(minutes) 分钟") { sleep = Date().addingTimeInterval(Double(minutes * 60)) }
              }
              Button("取消定时") { sleep = nil }
            } label: {
              panelRow(
                sleep.map { "暂停于 " + $0.formatted(date: .omitted, time: .shortened) } ?? "定时关闭",
                "timer")
            }
            Divider()
            Button {
              settings = true
            } label: {
              panelRow("播放信息", "info.circle")
            }
          }
        }
      }.padding(16).frame(width: 360).frame(maxHeight: 280)
        .background(Color(white: 0.065), in: .rect(cornerRadius: 24)).tint(.white)
        .onDisappear { interaction = Date() }
    }

    private func panelRow(_ title: String, _ icon: String) -> some View {
      HStack {
        Label(title, systemImage: icon)
        Spacer()
        Image(systemName: "chevron.right").foregroundStyle(.secondary)
      }.frame(minHeight: 40).contentShape(Rectangle())
    }
  }
#endif
