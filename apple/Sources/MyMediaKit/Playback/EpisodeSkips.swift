import Foundation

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

  func configured(episode: String, defaults: UserDefaults = .standard) -> Self {
    let markers = segments.map { marker -> Marker in
      guard ["op", "ed"].contains(marker.kind),
        let mode = defaults.string(forKey: "skipMode." + marker.kind)
      else { return marker }
      let action: String
      switch mode {
      case "off": action = "off"
      case "first" where (Int(episode) ?? 0) <= 1: action = "off"
      case "manual": action = "manual"
      case "auto", "first":
        // An off/manual response does not attest that it is safe to skip automatically.
        action = marker.action == "auto" ? "auto" : "manual"
      default: return marker
      }
      return Marker(kind: marker.kind, start: marker.start, end: marker.end, action: action)
    }
    return Self(revision: revision, duration: duration, segments: markers)
  }

  func matches(_ clip: Clip, duration seconds: Double) -> Bool {
    (clip.revision.isEmpty || clip.revision == String(revision)) && duration > 0
      && abs(duration - seconds) < 0.1
  }

  func active(at time: Double) -> Marker? {
    segments.first {
      $0.title != nil && ["auto", "manual"].contains($0.action)
        && $0.start >= 0 && $0.end <= duration && $0.end - $0.start < duration
        && $0.contains(time)
    }
  }
}

struct SkipState {
  var plan: EpisodeSkips?
  private var consumed = Set<String>()
  private var lastSeek: Double?
  func active(at time: Double) -> EpisodeSkips.Marker? {
    plan?.active(at: time)
  }

  mutating func userSeek(_ time: Double) {
    lastSeek = time
  }

  // Rewinding to watch a skipped passage should always allow it to play.
  mutating func automaticTarget(at time: Double) -> Double? {
    guard let marker = active(at: time),
      marker.action == "auto",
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
    guard !clip.series.isEmpty || !clip.episode.isEmpty else { return nil }
    guard UUID(uuidString: clip.id) != nil, let base = URL(string: address) else { return nil }
    let request = URLRequest(
      url: base.appending(path: "manage/segments/\(clip.id)"),
      cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeout)
    let (data, response) = try await URLSession.shared.data(for: request)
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

  var canUndoSkip: Bool { undoPosition != nil }

  private func offerUndo() {
    undoExpiry?.cancel()
    undoPosition = current
    undoExpiry = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(5)) } catch { return }
      self?.undoPosition = nil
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
    offerUndo()
    seek(marker.end, fromMarker: true)
  }

  func fetchSkips(_ clip: Clip, duration: Double) {
    guard !clip.series.isEmpty || !clip.episode.isEmpty else { return }
    skipTask = Task { [weak self, client] in
      let plan = try? await client.episodeSkips(clip, duration: duration)
      guard !Task.isCancelled else { return }
      self?.skips.plan = plan?.configured(episode: clip.episode)
    }
  }
}

extension PlayerModel {
  func playbackTarget(ready: Bool, done: Bool) -> Double? {

    guard ready, !done else { return nil }
    let target = skips.automaticTarget(at: current)
    if target != nil { offerUndo() }
    return target
  }
}
