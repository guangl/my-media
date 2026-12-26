import AVFoundation
import MediaPlayerCore
import MyMediaUI
import SwiftUI

struct PlaybackFeedback {
  var message = ""
  var amount = 0
  var lastJump = ContinuousClock.now
  var task: Task<Void, Never>?
}

struct AutoNext {
  let row: Clip
  let deadline: ContinuousClock.Instant

  init(row: Clip, now: ContinuousClock.Instant = .now) {
    self.row = row
    deadline = now + .seconds(5)
  }

  func due(at now: ContinuousClock.Instant = .now) -> Bool { now >= deadline }

  func remaining(at now: ContinuousClock.Instant = .now) -> Int {
    max(0, Int(ceil(now.duration(to: deadline) / .seconds(1))))
  }
}

extension PlayerScreen {
  var continuousNext: Clip? {
    guard let first = neighbor(1) else { return nil }
    guard skipSpecials, !movieSet, playlistID.isEmpty, clip.discFolder == nil,
      Int(first.season) == 0, Int(clip.season) != 0
    else { return first }
    return queue.drop(while: { $0.id != first.id }).first { Int($0.season) != 0 }
  }

  func closePlayback() {
    #if os(macOS)
      returnFromPlayer()
    #else
      dismiss()
    #endif
  }

  func stepRate(_ direction: Int) {
    selectRate(direction == 0 ? 1 : min(2, max(0.5, player.speed + Double(direction) * 0.25)))
  }

  func selectRate(_ rate: Double) {
    sessionControls.chooseRate(rate, for: player)
    player.notify(rate.formatted() + "×")
    showingSpeed = false
    interaction = Date()
  }

  var rateButton: some View {
    PlaybackRateButton(showingSpeed: $showingSpeed, choices: rateChoices)
  }

  var rateChoices: PlaybackRateChoices {
    PlaybackRateChoices(current: player.speed, select: selectRate)
  }

  func chapter(_ direction: Int) {
    guard let info = player.info else { return }
    let times = info.chapters.map(\.seconds).sorted()
    if direction < 0 {
      player.jumpTo(times.last { $0 < player.current - 1 } ?? 0)
    } else if let next = times.first(where: { $0 > player.current + 0.1 }) {
      player.jumpTo(next)
    }
  }

  func cycleTrack(_ kind: String) {
    guard let info = player.info else { return }
    let choices = player.availableTracks(kind)
    guard !choices.isEmpty else { return }
    let value: String
    if kind == "sid" {
      value = player.subtitle == "no" ? (player.previousCaption ?? choices[0]) : "no"
      if value == "no" { player.previousCaption = player.subtitle }
      player.restoreCaptionAt = nil
    } else {
      let index = choices.firstIndex(of: player.audio) ?? -1
      value = choices[(index + 1) % choices.count]
    }
    sessionControls.tracks[kind] = SessionTrack(
      kind, value: value, info: info, offline: player.offline != nil)
    player.selectTrack(kind, value: value)
  }

  func timeButton(_ info: SessionInfo) -> some View {
    let remaining = max(0, info.duration - scrub.position(current: player.current))
    let end = Date().addingTimeInterval(remaining / max(0.5, player.actualSpeed))
    let labels = [
      "−" + Self.playbackTime(remaining), Self.playbackTime(info.duration),
      end.formatted(date: .omitted, time: .shortened) + " 结束",
    ]
    return Button(labels[timeFormat]) { timeFormat = (timeFormat + 1) % labels.count }
      #if os(iOS)
        .buttonStyle(PhonePlayerButtonStyle())
      #else
        .buttonStyle(PlayerButtonStyle())
      #endif
      .fixedSize()
  }
}

struct PlaybackRateButton: View {
  @Binding var showingSpeed: Bool
  let choices: PlaybackRateChoices
  @State private var rateReset = false

  var body: some View {
    Button {
      if !rateReset { showingSpeed = true }
      rateReset = false
    } label: {
      Text(choices.current.formatted() + "×").font(.callout.bold()).monospacedDigit()
        .frame(minWidth: 44, minHeight: 36).contentShape(Rectangle())
    }
    .buttonStyle(
      PlayerRateButtonStyle(
        began: { rateReset = false },
        reset: {
          rateReset = true
          choices.select(1)
        })
    )
    .accessibilityLabel("播放速度").accessibilityValue(choices.current.formatted() + "×")
    .accessibilityAction(named: "恢复原速") { choices.select(1) }
    .help("选择播放速度，长按恢复原速")
  }
}

struct PlaybackRateChoices: View {
  static let rates = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2]
  let current: Double
  let select: (Double) -> Void

  var body: some View {
    ForEach(Self.rates, id: \.self) { rate in
      PlayerChoice(title: rate.formatted() + "×", selected: current == rate) {
        select(rate)
      }
    }
  }
}

extension PlayerModel {
  func notify(_ message: String, seconds: Double = 1) {
    feedback.task?.cancel()
    feedback.message = message
    feedback.task = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      self?.feedback.message = ""
      self?.feedback.amount = 0
    }
  }

  func availableTracks(_ kind: String) -> [String] {
    guard let info else { return [] }
    return SessionTrack.tracks(kind, info, offline != nil).compactMap { key, label in
      if kind == "sid", Int(key) != nil, !SubtitleWindow.supports(label) { return nil }
      return key
    }
  }

  func restoreRewindCaption() {
    guard let until = restoreCaptionAt, current >= until || ended else { return }
    restoreCaptionAt = nil
    subtitle = "no"
  }

  func skipBy(_ seconds: Int, now: ContinuousClock.Instant = .now) {
    if feedback.lastJump.duration(to: now) > .milliseconds(850)
      || feedback.amount.signum() != seconds.signum()
    {
      feedback.amount = 0
    }
    feedback.lastJump = now
    feedback.amount += seconds
    jumpTo(current + Double(seconds))
    notify((feedback.amount > 0 ? "+" : "") + "\(feedback.amount) 秒")
  }

  func jumpTo(_ target: Double) {
    guard !finished, let info, info.duration > 0, target.isFinite else { return }
    let origin = current
    if target >= info.duration { pause(true) }
    if let until = restoreCaptionAt, target >= until {
      restoreCaptionAt = nil
      subtitle = "no"
    }
    if target < origin, subtitle == "no" || restoreCaptionAt != nil,
      UserDefaults.standard.object(forKey: "rewindCaptions") as? Bool ?? true,
      let first = availableTracks("sid").first
    {
      subtitle = previousCaption ?? first
      restoreCaptionAt = max(0, target) + 10
    }
    seek(target)
    if abs(origin - current) > 1 {
      jumpOrigin = origin
      offerUndo(at: origin)
    }
  }
}

extension PlayerScreen {
  func loadNeighbors() async {
    guard paged else { return }
    let rows = queue
    if let index = rows.firstIndex(where: { $0.id == clip.id }),
      index >= 4 && rows.count - index > 4
    {
      return
    }
    let current = clip
    do {
      let page = try await EpisodeWindow.fetch(
        client, library: current.libraryID, clip: current, anchor: current.id)
      var items = page.items
      // A window can end in a long run of season-zero specials.
      if skipSpecials, let season = Int(current.season), season > 0,
        items.last.map({ Int($0.season) == 0 }) == true,
        let next = page.episodeSeasons.first(where: { (Int($0.season) ?? 0) > season }),
        !items.contains(where: { $0.season == next.season }),
        let more = try? await EpisodeWindow.fetch(
          client, library: current.libraryID,
          clip: current, anchor: "start:" + next.firstID)
      {
        items += more.items.filter { $0.season == next.season }
      }
      if !Task.isCancelled, !items.isEmpty { nearby = items }
    } catch {
      guard !Task.isCancelled, episodes.count <= 1, let mirror = LibraryMirror.shared else {
        return
      }
      if let rows = try? await mirror.episodes(client.address, relativeTo: current),
        !Task.isCancelled
      {
        nearby = rows.sorted {
          (Int($0.season) ?? 0, Int($0.episode) ?? 0, $0.path)
            < (Int($1.season) ?? 0, Int($1.episode) ?? 0, $1.path)
        }
      }
    }
  }
}
