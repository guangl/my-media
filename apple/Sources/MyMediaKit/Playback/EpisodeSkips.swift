import Foundation
import MyMediaTransport

struct EpisodeSkips: Codable {
  struct Marker: Codable {
    let kind: String
    let start: Double
    let end: Double
    let action: String

    var title: String? {
      switch kind {
      case "op": "跳过片头"
      case "ed": "跳过片尾"
      case "recap": "跳过前情回顾"
      case "preview": "跳过下集预告"
      default: nil
      }
    }

    func contains(_ time: Double) -> Bool {
      start <= time && time < end
    }
  }

  let revision: Int64
  let duration: Double
  let segments: [Marker]

  func matches(_ clip: Clip, duration seconds: Double) -> Bool {
    (clip.revision.isEmpty || clip.revision == String(revision)) && duration > 0
      && abs(duration - seconds) < 0.1
  }

  var skippable: [Marker] {
    segments.filter {
      $0.title != nil && ["auto", "manual"].contains($0.action)
        && $0.start >= 0 && $0.start < $0.end && $0.end <= duration
        && $0.end - $0.start < duration
    }
  }

  func active(at time: Double) -> Marker? {
    skippable.first { $0.contains(time) }
  }
}

struct SkipState {
  var plan: EpisodeSkips?
  var scope: String?
  var firstInSession = true

  func shouldSkip(_ marker: EpisodeSkips.Marker, defaults: UserDefaults = .standard) -> Bool {
    let choice = scope.flatMap { defaults.string(forKey: "skip." + marker.kind + "." + $0) }
    switch choice {
    case "manual": return false
    case "auto": return true
    case "afterFirst": return !firstInSession
    default: return marker.action == "auto"
    }
  }
  private var consumed = Set<String>()
  private var lastSeek: Double?
  func active(at time: Double) -> EpisodeSkips.Marker? {
    plan?.active(at: time)
  }

  private(set) var usedOpeningFallback = false

  func manualOpening(at time: Double, duration: Double, chapters: [Double]) -> Double? {
    guard !usedOpeningFallback, duration >= 300, time >= 0,
      time < 90,
      plan?.segments.contains(where: { $0.kind == "op" }) != true
    else { return nil }
    // Anchor the estimate to the file, never to the moving playhead.
    let limit = min(90, duration / 10)
    let end = chapters.filter { $0 > 1 && $0 <= limit }.min() ?? limit
    guard time + 1 < end, plan?.segments.contains(where: { $0.start < end && $0.end > 0 }) != true
    else { return nil }
    return end
  }

  mutating func markOpeningSkipped() { usedOpeningFallback = true }

  // An unmarked ending is offered only on demand and never enters automaticTarget.
  func manualEnding(at time: Double, duration: Double, chapters: [Double]) -> Double? {
    guard duration >= 300, time >= duration - min(150, duration / 10), time < duration - 1,
      plan?.segments.contains(where: { $0.kind == "ed" }) != true
    else { return nil }
    let end = chapters.filter { $0 > time && $0 < duration }.min() ?? duration
    guard time + 1 < end,
      plan?.segments.contains(where: { $0.start < end && $0.end > time }) != true
    else { return nil }
    return end
  }

  mutating func userSeek(_ time: Double) {
    lastSeek = time
  }

  // Rewinding to watch a skipped passage should always allow it to play.
  mutating func automaticTarget(at time: Double) -> Double? {
    guard let marker = active(at: time),
      shouldSkip(marker),
      consumed.insert(marker.kind).inserted,
      !marker.contains(lastSeek ?? -1)
    else { return nil }
    return marker.end
  }
}

extension PlaybackClient {
  func episodeSkips(_ clip: Clip, duration: Double, timeout: TimeInterval = 5) async throws
    -> EpisodeSkips?
  {
    guard clip.supportsEpisodeSkips else { return nil }
    guard UUID(uuidString: clip.id) != nil, let base = URL(string: address) else { return nil }
    let request = URLRequest(
      url: base.appending(path: "manage/segments/\(clip.id)"),
      cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeout)
    let (data, response) = try await PendingReads.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else { return nil }
    let plan = try JSONDecoder().decode(EpisodeSkips.self, from: data)
    return plan.matches(clip, duration: duration) ? plan : nil
  }
}

extension PlayerModel {
  var skipMarker: EpisodeSkips.Marker? {
    guard !ended, error.isEmpty else { return nil }
    return skips.active(at: current)
  }

  var canUndoSkip: Bool { undoPosition != nil && !ended && error.isEmpty }

  func acceptSeek(at time: Double) -> Bool {
    guard let target = pendingSeek.destination, pendingSeek.accept(time) else { return false }
    // Near the boundary a sub-second seek is indistinguishable from normal progress.
    guard let origin = pendingSeek.skipOrigin, target - origin >= 1, time >= target - 0.1,
      time > origin
    else { return true }
    offerUndo(at: origin)
    return true
  }

  func offerUndo(at origin: Double) {
    undoExpiry?.cancel()
    undoPosition = origin
    undoExpiry = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(5)) } catch { return }
      self?.undoPosition = nil
      self?.jumpOrigin = nil
    }
  }

  func undoSkip() {
    guard let position = undoPosition else { return }
    undoExpiry?.cancel()
    seek(position)
  }

  func skipCurrentMarker() {
    guard let marker = skipMarker else { return }
    // Skipping a recap is not a scrub into an adjacent opening.
    seek(marker.end, fromMarker: true)
  }

  func fetchSkips(_ clip: Clip, duration: Double) {
    guard !clip.series.isEmpty || !clip.episode.isEmpty else { return }
    skipTask = Task { [weak self, client] in
      for attempt in 0..<2 {
        if let plan = try? await client.episodeSkips(clip, duration: duration) {
          guard !Task.isCancelled else { return }
          self?.skips.plan = plan
          return
        }
        guard attempt == 0, !Task.isCancelled else { return }
        do { try await Task.sleep(for: .seconds(1)) } catch { return }
      }
    }
  }
}

extension PlayerModel {
  func playbackTarget(ready: Bool, done: Bool) -> Double? {

    guard ready, !done else { return nil }
    return skips.automaticTarget(at: current)
  }
}
