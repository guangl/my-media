import MediaPlayer
import SwiftUI

@MainActor
final class MediaKeys {
  private static weak var owner: MediaKeys?
  private var targets: [(MPRemoteCommand, Any)] = []

  init(_ model: PlayerModel, skip: Int) {
    Self.owner?.stop()
    Self.owner = self
    let center = MPRemoteCommandCenter.shared()
    func bind(_ command: MPRemoteCommand, _ apply: @escaping @MainActor (PlayerModel) -> Void) {
      command.isEnabled = true
      let token = command.addTarget { @Sendable [weak model] _ in
        Task { @MainActor in
          if let model, model === Self.owner?.model { apply(model) }
        }
        return .success
      }
      targets.append((command, token))
    }
    self.model = model
    bind(center.playCommand) { $0.pause(false, remote: true) }
    bind(center.pauseCommand) { $0.pause(true) }
    bind(center.togglePlayPauseCommand) { $0.pause(!$0.paused, remote: true) }
    center.skipForwardCommand.preferredIntervals = [NSNumber(value: skip)]
    center.skipBackwardCommand.preferredIntervals = [NSNumber(value: skip)]
    bind(center.skipForwardCommand) { $0.seek($0.current + Double(skip)) }
    bind(center.skipBackwardCommand) { $0.seek($0.current - Double(skip)) }
    let position = center.changePlaybackPositionCommand
    position.isEnabled = true
    let token = position.addTarget { @Sendable [weak model] event in
      guard let seconds = (event as? MPChangePlaybackPositionCommandEvent)?.positionTime,
        seconds.isFinite, seconds >= 0
      else { return .commandFailed }
      Task { @MainActor in
        guard let model, model === Self.owner?.model, !model.finished else { return }
        model.seek(seconds)
      }
      return .success
    }
    targets.append((position, token))
  }

  private weak var model: PlayerModel?
  private var artwork: MPMediaItemArtwork?
  #if os(iOS)
    private var source: LivePoster?
    private var loading: Task<Void, Never>?

    private func loadArtwork(_ poster: LivePoster?) {
      guard source != poster else { return }
      loading?.cancel()
      artwork = nil
      source = poster
      guard let poster else { return }
      loading = Task { [weak self] in
        guard let cover = await poster.cover(), !Task.isCancelled, let self,
          Self.owner === self, !UserDefaults.standard.bool(forKey: "hideLiveTitles")
        else { return }
        let image = UIImage(cgImage: cover)
        artwork = MPMediaItemArtwork(boundsSize: image.size) { @Sendable _ in image }
      }
    }
  #endif

  func update(_ clip: Clip) {
    guard Self.owner === self, let model, let info = model.info else { return }
    #if os(iOS)
      let hidden = UserDefaults.standard.bool(forKey: "hideLiveTitles")
      loadArtwork(
        hidden
          ? nil
          : LivePoster(
            clip: clip, server: model.client.address, local: model.offline?.copy.poster))
    #else
      let hidden = false
    #endif
    let center = MPNowPlayingInfoCenter.default()
    center.nowPlayingInfo = Self.metadata(
      title: clip.display, hidden: hidden, duration: info.duration, position: model.current,
      rate: Double(model.effectiveRate), artwork: artwork)
    #if os(macOS)
      center.playbackState = model.paused ? .paused : .playing
    #endif
  }

  static func metadata(
    title: String, hidden: Bool, duration: Double, position: Double, rate: Double,
    artwork: MPMediaItemArtwork? = nil
  ) -> [String: Any] {
    var info: [String: Any] = [
      MPMediaItemPropertyTitle: hidden ? "正在观看" : title,
      MPMediaItemPropertyPlaybackDuration: duration,
      MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.video.rawValue,
      MPNowPlayingInfoPropertyElapsedPlaybackTime: position,
      MPNowPlayingInfoPropertyPlaybackRate: rate,
    ]
    if !hidden { info[MPMediaItemPropertyArtwork] = artwork }
    return info
  }

  func stop() {
    #if os(iOS)
      loadArtwork(nil)
    #endif
    for (command, token) in targets { command.removeTarget(token) }
    targets.removeAll()
    if Self.owner === self {
      Self.owner = nil
      #if os(macOS)
        MPNowPlayingInfoCenter.default().playbackState = .stopped
      #endif
      MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }
  }
}

extension PlayerScreen {
  var speedMenu: some View {
    Picker(
      "播放速度",
      selection: Binding(
        get: { player.actualSpeed },
        set: { sessionControls.chooseRate($0, for: player) }
      )
    ) {
      ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2], id: \.self) { rate in
        Text(rate.formatted() + "×").tag(rate)
      }
    }.pickerStyle(.inline)
  }

  func transportLabel(_ info: SessionInfo) -> String {
    [playbackMode(info), info.reason, player.pending ? "进度待同步" : ""]
      .filter { !$0.isEmpty }.joined(separator: " · ")
  }

  func playbackMode(_ info: SessionInfo) -> String {
    if player.offline != nil { return "本地播放" }
    if info.url.hasSuffix("/compatible.mp4") { return "兼容播放" }
    return ["direct": "原画直放", "remux": "仅换封装", "audio": "仅转音轨", "video": "视频转码"][info.mode]
      ?? info.mode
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
    let local = exactVersion ? nil : DownloadStore.shared?.preferredLocal(client.address, for: row)
    let row = local ?? row
    pendingEpisode = nil
    if row.id != clip.id, player.offline != nil, !row.downloaded(on: client) {
      pendingEpisode = row
      return
    }
    switchTo(row)
  }

  func switchTo(_ row: Clip) {
    let old = player
    player = old.take(row.id) ?? PlayerModel(client: client)
    old.close()
    clip = row
    revision = UUID()
    scrub = PlayerScrub()
  }

  private func applyInitialMark(_ model: PlayerModel) {
    if let mark = initialMark, mark.itemID == clip.id, model.info != nil {
      model.seekToPoint(mark)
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

  static func shouldHideControls(idle: TimeInterval, interacting: Bool, paused: Bool) -> Bool {
    idle > 5 && !interacting && !paused
  }

  private func refreshControls(_ model: PlayerModel) {
    let now = Date()
    if visible
      && Self.shouldHideControls(
        idle: now.timeIntervalSince(interaction), interacting: keepControls || dragging || settings,
        paused: model.paused)
    {
      visible = false
    }
    if let sleep, now >= sleep {
      self.sleep = nil
      model.pause(true)
      #if os(macOS)
        returnFromPlayer()
      #else
        dismiss()
      #endif
    }
  }

  enum EndAction: Equatable {
    case replay
    case next(Clip)
    case pause, exit
  }

  func completionAction(mode: String) -> EndAction {
    switch mode {
    case "one": return .replay
    case "stop": return .pause
    case "exit": return .exit
    case "shuffle":
      return queue.filter { $0.id != clip.id }.randomElement().map(EndAction.next) ?? .replay
    case "loop":
      guard let row = queue.first, queue.count > 1 else { return .replay }
      return .next(neighbor(1) ?? row)
    default:
      return neighbor(1).map(EndAction.next) ?? .exit
    }
  }

  private func advance(_ model: PlayerModel) {
    switch completionAction(mode: repeatMode) {
    case .replay: model.pause(false)
    case .next(let row): select(row)
    case .pause: break
    case .exit:
      #if os(macOS)
        returnFromPlayer()
      #else
        dismiss()
      #endif
    }
  }

  func run(_ model: PlayerModel) async {
    if model.info == nil {
      let restart = restartOnce
      restartOnce = false
      await model.open(clip, mode: mode, fromStart: restart)
    }
    guard !Task.isCancelled, model === player else { return }
    sessionControls.apply(to: model)
    var reported = false
    var handledEnd = false
    rememberPlaylist(model)
    applyInitialMark(model)
    interaction = Date()
    #if os(macOS)
      model.setVolume(volume)
    #else
      defer { PhoneActions.shared.stop(model) }
    #endif
    let keys = MediaKeys(model, skip: skip)
    defer { keys.stop() }
    var lastRate: Float?
    var last = Date.distantPast
    while !Task.isCancelled {
      refreshControls(model)
      model.tick()
      if !reported && model.ready && !model.paused && model.error.isEmpty {
        reported = true
        onPlaying?(clip)
      }
      if !model.ended { handledEnd = false }
      if model.ended && pendingEpisode == nil && !handledEnd {
        handledEnd = true
        advance(model)
        if model !== player { return }
      }
      if Date().timeIntervalSince(last) > 1 || lastRate != model.effectiveRate {
        lastRate = model.effectiveRate
        if model.ready && !model.finished && model.reviewAt == nil { keys.update(clip) }
        #if os(iOS)
          PhoneActions.shared.playback(model, clip: clip)
        #endif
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

struct SessionControls {
  var rate: Double?
  var tracks = [String: SessionTrack]()

  @MainActor mutating func chooseRate(_ value: Double, for model: PlayerModel) {
    rate = value
    model.trackPreferences?.rememberRate(value)
    model.setRate(value)
  }

  @MainActor func apply(to model: PlayerModel) {
    if let rate { model.setRate(rate) }
    guard let info = model.info else { return }
    for (kind, choice) in tracks {
      if let value = choice.resolve(
        kind, info: info, offline: model.offline != nil, native: model.engine == "apple")
      {
        model.track(kind, value: value)
      }
    }
  }
}

extension SessionControls {
  static func toggleMute(volume: inout Double, previous: inout Double) {
    if volume == 0 {
      volume = previous
    } else {
      previous = volume
      volume = 0
    }
  }
}

extension PlayerScreen {
  static func playbackTime(_ seconds: Double) -> String {
    let time = clockText(seconds)
    return time.hasPrefix("0:") ? String(time.dropFirst(2)) : time
  }

}
