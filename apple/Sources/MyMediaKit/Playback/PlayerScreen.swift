import AVKit
import SwiftUI

struct PlayerScreen: View {
  let client: PlaybackClient
  let episodes: [Clip]
  let mode: String
  let playlistID: String
  let initialMark: VideoMark?
  @State private var restartOnce: Bool
  @State var clip: Clip
  @State var player: PlayerModel
  @State var dragging = false
  @State var target = 0.0
  @State var jump = ""
  @State var repeatMode = "next"
  @State var sleep: Date?
  @State var preview: URL?
  @State var settings = false
  @State var revision = UUID()
  @State var locked = false
  @State var visible = true
  @State var interaction = Date()
  @State var volume = 1.0
  @State var dimming = 0.0
  @State var measurement = ""
  @AppStorage("backKey") var backKey = "j"
  @AppStorage("forwardKey") var forwardKey = "l"
  @Environment(\.scenePhase) var phase
  @AppStorage("skipSeconds") var skip = 10
  @AppStorage("resumeBack") var back = 0
  @AppStorage("completePercent") var percent = 95
  @AppStorage("cacheMiB") var limit = 128
  @AppStorage("cacheMode") var cache = "memory"

  init(
    client: PlaybackClient, clip: Clip, episodes: [Clip], mode: String, model: PlayerModel? = nil,
    initialMark: VideoMark? = nil, fromStart: Bool = false, playlistID: String = "",
    playMode: String = "next"
  ) {
    self.client = client
    self.episodes = episodes
    self.mode = mode
    self.playlistID = playlistID
    _repeatMode = State(initialValue: playMode)
    self.initialMark = initialMark
    _restartOnce = State(initialValue: fromStart)
    _clip = State(initialValue: clip)
    _player = State(initialValue: model ?? PlayerModel(client: client))
  }

  var queue: [Clip] {
    if !playlistID.isEmpty { return episodes.filter(\.playable) }
    var seen = Set<String>()
    return episodes.filter { row in
      guard row.playable, !row.episode.isEmpty else { return false }
      let key = row.season + "-" + row.episode
      if key == clip.season + "-" + clip.episode && row.id != clip.id { return false }
      return seen.insert(key).inserted
    }
  }

  private func neighbor(_ offset: Int) -> Clip? {
    let list = queue
    guard let index = list.firstIndex(where: { $0.id == clip.id }) else { return nil }
    let target = index + offset
    if list.indices.contains(target) { return list[target] }
    return repeatMode == "loop" ? (offset > 0 ? list.first : list.last) : nil
  }

  func select(_ row: Clip) {
    let old = player
    player = old.take(row.id) ?? PlayerModel(client: client)
    old.close()
    clip = row
    revision = UUID()
    dragging = false
  }

  var body: some View {
    VStack(spacing: 8) {
      screen
        .overlay(alignment: .bottom) { overlay }
        .contentShape(Rectangle())
        .modifier(
          PlaybackGestures(
            model: player, locked: locked, seconds: skip, volume: $volume,
            dimming: $dimming, visible: $visible, interaction: $interaction))
      if let info = player.info, !locked && (visible || player.paused || dragging) {
        timeline(info)
        transport
        Text(transportLabel(info)).font(.caption).foregroundStyle(.secondary).lineLimit(2)
      }
    }
    .padding(12).background(.black).preferredColorScheme(.dark)
    .navigationTitle(clip.display)
    .toolbar {
      Button(locked ? "解锁" : "锁定", systemImage: locked ? "lock.fill" : "lock.open") {
        locked.toggle()
        interaction = Date()
        visible = true
      }
      Button("画中画", systemImage: "pip") { player.toggleWindow() }.disabled(
        locked || player.info == nil)
      Button("添加书签", systemImage: "bookmark") { addBookmark(player) }
        .disabled(locked || player.info == nil || player.marks.saving)
      Button("播放设置", systemImage: "slider.horizontal.3") { settings = true }.disabled(locked)
    }
    .onChange(of: volume) { _, value in player.setVolume(value) }
    .onChange(of: settings) { _, _ in interaction = Date() }
    .onChange(of: dragging) { _, _ in interaction = Date() }
    .sheet(isPresented: $settings) { options }
    .task(id: revision) { await run(player) }
    .task(id: revision) { await player.marks.load(client, item: clip.id) }
    .onDisappear { player.close() }
    #if os(iOS)
      .onChange(of: phase) { _, value in
        if value == .background && player.floating?.isPictureInPictureActive != true {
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

  @ViewBuilder var screen: some View {
    ZStack {
      Color.black
      if player.engine == "apple" {
        #if os(iOS)
          InlinePlayer(model: player).id(revision).allowsHitTesting(false)
        #else
          VideoPlayer(player: player.native).allowsHitTesting(false)
        #endif
      }
      #if os(macOS)
        if let image = player.image {
          Image(decorative: image, scale: 1).resizable().scaledToFit()
        }
      #endif
      if let local = player.offline, let index = local.externalIndex(player.subtitle) {
        OfflineCaptions(local: local, index: index, time: player.current).id(
          local.session.session + player.subtitle)
      } else if player.engine == "apple", let info = player.info,
        let track = Int(player.subtitle), track > 0, let url = try? client.mediaURL(info)
      {
        SubtitleOverlay(url: url, track: track - 1, time: player.current, native: player.native)
          .id(info.session + player.subtitle)
      }
      if !player.error.isEmpty {
        VStack {
          Text(player.error)
          Button("重新连接") { select(clip) }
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
      Text("临时 2×").padding()
    }
  }

  private func timeline(_ info: SessionInfo) -> some View {
    HStack {
      Text(clockText(dragging ? target : player.current))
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
      Text(clockText(info.duration))
    }.font(.caption.monospacedDigit())
      .task(id: dragging ? Int(target) : -1) {
        guard dragging, let url = try? client.mediaURL(info) else { return }
        do { try await Task.sleep(for: .milliseconds(140)) } catch { return }
        preview = url.deletingLastPathComponent().appending(path: "\(Int(target)).jpg")
      }
  }

  var transport: some View {
    HStack(spacing: 14) {
      Button("上一集", systemImage: "backward.end.fill") { if let row = neighbor(-1) { select(row) } }
        .disabled(neighbor(-1) == nil)
      Button("后退", systemImage: "gobackward") { player.seek(player.current - Double(skip)) }
        .keyboardShortcut(KeyEquivalent(backKey.first ?? "j"), modifiers: [])
      Button(player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill") {
        player.pause(!player.paused)
      }
      .keyboardShortcut(.space, modifiers: [])
      Button("前进", systemImage: "goforward") { player.seek(player.current + Double(skip)) }
        .keyboardShortcut(KeyEquivalent(forwardKey.first ?? "l"), modifiers: [])
      Button("下一集", systemImage: "forward.end.fill") { if let row = neighbor(1) { select(row) } }
        .disabled(neighbor(1) == nil)
      Menu {
        ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2], id: \.self) { rate in
          Button(rate.formatted() + "×") { player.setRate(rate) }
        }
      } label: {
        Text(player.actualSpeed.formatted() + "×").frame(minWidth: 54, minHeight: 44)
      }
    }.buttonStyle(.borderless).labelStyle(.iconOnly).controlSize(.large)
  }

  func transportLabel(_ info: SessionInfo) -> String {
    let label = ["direct": "原画直放", "remux": "仅换封装", "audio": "仅转音轨"][info.mode] ?? info.mode
    return label + " · " + info.reason + (player.pending ? " · 进度待同步" : "")
  }

}

extension PlayerScreen {
  private func applyInitialMark(_ model: PlayerModel) {
    if let mark = initialMark, mark.itemID == clip.id, model.info != nil {
      if mark.end > mark.start {
        model.loop.begin(mark.start)
        model.loop.finish(mark.end)
      }
      model.seek(mark.start)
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
    rememberPlaylist(model)
    applyInitialMark(model)
    model.setVolume(volume)
    interaction = Date()
    var last = Date.distantPast
    while !Task.isCancelled {
      if visible && !dragging && !settings && !model.paused
        && Date().timeIntervalSince(interaction) > 5
      {
        visible = false
      }
      model.draw()
      model.tick()
      if let sleep, Date() >= sleep {
        model.pause(true)
        self.sleep = nil
      }
      if model.ended {
        if repeatMode == "one" {
          model.pause(false)
        } else if repeatMode == "shuffle",
          let next = queue.filter({ $0.id != clip.id }).randomElement()
        {
          select(next)
          return
        } else if ["next", "loop"].contains(repeatMode), let next = neighbor(1) {
          select(next)
          return
        }
      }
      if Date().timeIntervalSince(last) > 1 && ["next", "loop"].contains(repeatMode) {
        model.prefetch(neighbor(1))
        last = Date()
      }
      do { try await Task.sleep(for: .milliseconds(model.paused ? 60 : 16)) } catch { return }
    }
  }
}
