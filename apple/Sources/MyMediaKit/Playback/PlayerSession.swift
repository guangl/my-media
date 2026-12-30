import SwiftUI

extension PlayerScreen {
  func transportLabel(_ info: SessionInfo) -> String {
    [
      playbackMode(info), player.matroska == nil ? info.reason : "Apple 硬件解码",
      player.pending ? "进度待同步" : "",
    ]
    .filter { !$0.isEmpty }.joined(separator: " · ")
  }

  func playbackMode(_ info: SessionInfo) -> String {
    if player.offline != nil { return "本地播放" }
    if info.url.hasSuffix("/compatible.mp4") { return "兼容播放" }
    return ["direct": "原画直放", "remux": "仅换封装", "audio": "仅转音轨", "video": "视频转码"][info.mode]
      ?? info.mode
  }

  var queue: [Clip] {
    if movieSet || !playlistID.isEmpty {
      return episodes.filter(\.playable).map { $0.id == queueItemID ? clip : $0 }
    }
    guard clip.supportsEpisodeSkips else { return [] }
    if let folder = clip.discFolder {
      return episodes.filter {
        $0.playable && $0.discFolder == folder && $0.season == clip.season && !$0.episode.isEmpty
      }
      .sorted { $0.path < $1.path }
    }
    var seen = Set<String>()
    return episodes.compactMap { row -> Clip? in
      guard row.playable, row.supportsEpisodeSkips, !row.episode.isEmpty,
        row.libraryID == clip.libraryID, row.series == clip.series,
        row.workKey.isEmpty || clip.workKey.isEmpty || row.workKey == clip.workKey
      else { return nil }
      let key = row.season + "-" + row.episode
      guard seen.insert(key).inserted else { return nil }
      return key == clip.season + "-" + clip.episode ? clip : row
    }
  }

  var hasQueueChoices: Bool { paged || queue.count > 1 }

  func neighbor(_ offset: Int, wrap: Bool = true, skippingSpecials: Bool = false) -> Clip? {
    var list = queue
    if skippingSpecials, !movieSet, playlistID.isEmpty, clip.discFolder == nil,
      Int(clip.season) != 0
    {
      list.removeAll { Int($0.season) == 0 }
    }
    guard list.count > 1, let index = list.firstIndex(where: { $0.id == clip.id }) else {
      return nil
    }
    let target = index + offset
    guard list.indices.contains(target) else {
      return wrap && repeatMode == "loop" ? (offset > 0 ? list.first : list.last) : nil
    }
    let next = list[target]
    guard playlistID.isEmpty, !movieSet, clip.discFolder == nil else { return next }
    if clip.season == next.season {
      if let start = Int(clip.episode), let end = Int(next.episode),
        end.subtractingReportingOverflow(start).partialValue != offset
      {
        return nil
      }
    } else if let start = Int(clip.season), let end = Int(next.season), start > 0, end > 0 {
      let later = offset > 0 ? next : clip
      guard end - start == offset, Int(later.episode) == 1 else { return nil }
      // Filtering unplayable rows must not make a penultimate episode the season finale.
      let earlier = offset > 0 ? clip : next
      if let number = Int(earlier.episode),
        episodes.contains(where: {
          $0.season == earlier.season && (Int($0.episode) ?? 0) > number
            && $0.series == earlier.series && $0.libraryID == earlier.libraryID
        })
      {
        return nil
      }
    }
    return next
  }

  struct Step {
    let row: Clip
    let label: String
  }

  func step(_ offset: Int) -> Step? {
    let forward = offset > 0
    if !relatedMovies.isEmpty {
      guard
        let index = relatedMovies.firstIndex(where: { $0.id == queueItemID || $0.id == clip.id }),
        relatedMovies.indices.contains(index + offset)
      else { return nil }
      return Step(row: relatedMovies[index + offset], label: forward ? "下一部" : "上一部")
    }
    guard let row = neighbor(offset, wrap: false, skippingSpecials: skipSpecials) else {
      return nil
    }
    if movieSet { return Step(row: row, label: forward ? "下一部" : "上一部") }
    guard clip.supportsEpisodeSkips, row.supportsEpisodeSkips else { return nil }
    if playlistID.isEmpty, clip.season != row.season,
      (Int(clip.season) ?? 0) > 0, (Int(row.season) ?? 0) > 0
    {
      return Step(row: row, label: forward ? "下一季首集" : "上一季末集")
    }
    return Step(row: row, label: forward ? "下一集" : "上一集")
  }

  func select(_ row: Clip) {
    let requestedID = row.id
    let local = exactVersion ? nil : DownloadStore.shared?.preferredLocal(client.address, for: row)
    let row = local ?? row
    pendingEpisode = nil
    if row.id != clip.id, player.offline != nil, !row.downloaded(on: client) {
      pendingEpisode = row
      return
    }
    switchTo(row, requestedID: requestedID)
  }

  func switchTo(_ row: Clip, requestedID: String? = nil) {
    if row.id != clip.id { queueItemID = requestedID ?? row.id }
    interaction = Date()
    autoNext = nil
    showingEnd = false
    detachedID = nil
    reconnectPrompt = false
    hoverTime = nil
    visible = true
    let old = player
    if row.id != clip.id { compatibility = false }
    player =
      compatibility
      ? PlayerModel(client: client, downloads: nil)
      : old.take(row.id) ?? PlayerModel(client: client)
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
    idle >= 3 && !interacting && !paused
  }

  private func refreshControls(_ model: PlayerModel) {
    let now = Date()
    if visible
      && Self.shouldHideControls(
        idle: now.timeIntervalSince(interaction), interacting: keepControls || dragging,
        paused: model.paused)
    {
      visible = false
    }
    if let sleep, now >= sleep {
      autoNext = nil
      self.sleep = nil
      model.pause(true)
      closePlayback()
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
      return continuousNext.map(EndAction.next) ?? (stayAtEnd ? .pause : .exit)
    }
  }

  private func updatePlayback(_ model: PlayerModel, keys: MediaKeys) {
    if model.ready && !model.finished && model.reviewAt == nil { keys.update(clip) }
    #if os(iOS)
      PhoneActions.shared.playback(model, clip: clip)
    #endif
    if !model.ended && !compatibility {
      model.prefetch(
        repeatMode == "next" ? continuousNext : repeatMode == "loop" ? neighbor(1) : nil)
    }
  }

  private func beginEpisode(_ model: PlayerModel) {
    if sessionControls.firstEpisode == nil { sessionControls.firstEpisode = clip.id }
    model.skips.firstInSession = sessionControls.firstEpisode == clip.id
    resumedAt = model.current > 0 && initialMark == nil ? model.current : nil
    introTitle = true
  }

  private func handleEnd(_ model: PlayerModel, handled: inout Bool) {
    guard model.ended else {
      if handled {
        autoNext = nil
        showingEnd = false
        handled = false
      }
      return
    }
    guard !dragging, pendingEpisode == nil else {
      autoNext = nil
      return
    }
    if !handled {
      handled = true
      phonePanel = nil
      showingSpeed = false
      if let count = remainingEpisodes {
        remainingEpisodes = count > 1 ? count - 1 : nil
        if count <= 1 {
          closePlayback()
          return
        }
      }
      finishEpisode(model)
    }
    if let next = autoNext, next.due() {
      autoNext = nil
      select(next.row)
    }
  }

  private func finishEpisode(_ model: PlayerModel) {
    switch completionAction(mode: repeatMode) {
    case .replay: model.pause(false)
    case .next(let row): if !choosingEpisode { autoNext = AutoNext(row: row) }
    case .pause: showingEnd = true
    case .exit: closePlayback()
    }
  }

  func run(_ model: PlayerModel) async {
    if model.info == nil {
      let restart = restartOnce
      restartOnce = false
      await model.open(clip, mode: compatibility ? "compatible" : mode, fromStart: restart)
    }
    guard !Task.isCancelled, model === player else { return }
    sessionControls.apply(to: model)
    var reported = false
    var handledEnd = false
    beginEpisode(model)
    let introEnd = ContinuousClock.now + .seconds(4)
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
    while !Task.isCancelled && !model.finished && model === player {
      refreshControls(model)
      if introTitle && .now >= introEnd {
        introTitle = false
        resumedAt = nil
      }
      model.tick()
      if !reported && model.ready && !model.paused && model.error.isEmpty {
        reported = true
        onPlaying?(clip)
      }
      handleEnd(model, handled: &handledEnd)
      if model !== player { return }
      if Date().timeIntervalSince(last) > 1 || lastRate != model.effectiveRate {
        lastRate = model.effectiveRate
        updatePlayback(model, keys: keys)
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
  var firstEpisode: String?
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
