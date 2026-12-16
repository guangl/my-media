import SwiftUI

extension PlayerScreen {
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

  private func refreshControls(_ model: PlayerModel) {
    let now = Date()
    if visible && !keepControls && !dragging && !settings && !model.paused
      && now.timeIntervalSince(interaction) > 5
    {
      visible = false
    }
    if let sleep, now >= sleep {
      model.pause(true)
      self.sleep = nil
    }
  }

  private func advance(_ model: PlayerModel) {
    if repeatMode == "one" {
      model.pause(false)
    } else if repeatMode == "shuffle",
      let next = queue.filter({ $0.id != clip.id }).randomElement()
    {
      select(next)
    } else if ["next", "loop"].contains(repeatMode), let next = neighbor(1) {
      select(next)
    }
  }

  func run(_ model: PlayerModel) async {
    model.limit = limit
    model.cache = cache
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
    model.setVolume(volume)
    interaction = Date()
    var last = Date.distantPast
    while !Task.isCancelled {
      refreshControls(model)
      model.mpv?.automaticCrop = picture.automaticCrop
      model.drawWithoutDisplayLink()
      model.tick()
      if !reported && model.ready && !model.paused && model.error.isEmpty {
        reported = true
        onPlaying?(clip)
      }
      if !model.ended { handledEnd = false }
      if model.ended && !quickEpisodes && pendingEpisode == nil && !handledEnd {
        handledEnd = true
        advance(model)
        if model !== player { return }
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

struct SessionControls {
  var rate: Double?
  var tracks = [String: SessionTrack]()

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
