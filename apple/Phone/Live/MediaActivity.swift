import ActivityKit
import AppIntents
import Foundation

#if !WIDGET_EXTENSION
  import MyMediaKit
  import UIKit
#endif

struct ResumeMediaIntent: AppIntent {
  static let title: LocalizedStringResource = "继续观看"
  static let supportedModes: IntentModes = .foreground
  @MainActor func perform() async throws -> some IntentResult {
    #if !WIDGET_EXTENSION
      PhoneActions.shared.open(.resume)
    #endif
    return .result()
  }
}

struct MediaActivity: ActivityAttributes {
  let downloading: Bool
  struct ContentState: Codable, Hashable {
    let title: String
    let detail: String
    let phase: String
    let metric: String
    let summary: String
    let progress: Double?
    let paused: Bool
    var poster: Data?
    var percent: String? {
      progress?.formatted(.percent.precision(.fractionLength(0)).rounded(rule: .down))
    }
  }
}

struct ToggleMediaIntent: LiveActivityIntent {
  static let title: LocalizedStringResource = "播放或暂停"
  static let isDiscoverable = false
  @MainActor func perform() async throws -> some IntentResult {
    #if !WIDGET_EXTENSION
      PhoneActions.shared.togglePlayback()
    #endif
    return .result()
  }
}

#if !WIDGET_EXTENSION
  @MainActor final class ActivityPresenter {
    private typealias Session = Activity<MediaActivity>
    private var current: [Bool: Session] = [:]
    private var sent: [Bool: Date] = [:]
    private var last: [Bool: MediaActivity.ContentState] = [:]
    private var updates: [Bool: Task<Void, Never>] = [:]
    private var pending: [Bool: PhoneActions.Status] = [:]
    private var hidden = Set<Bool>()
    private var sources: [Bool: LivePoster] = [:]
    private var covers: [Bool: Data] = [:]
    private var loading: [Bool: Task<Void, Never>] = [:]

    private func loadPoster(_ source: LivePoster?, for kind: Bool) {
      guard sources[kind] != source else { return }
      loading.removeValue(forKey: kind)?.cancel()
      sources[kind] = source
      covers[kind] = nil
      guard let source else { return }
      loading[kind] = Task { [weak self] in
        guard let data = await source.thumbnail(), !Task.isCancelled,
          let self, let status = self.pending[kind], self.sources[kind] == source
        else { return }
        self.covers[kind] = data
        self.present(kind, status)
      }
    }

    nonisolated private static func write(
      id: String, content: ActivityContent<MediaActivity.ContentState>? = nil
    ) async {
      guard let activity = Session.activities.first(where: { $0.id == id }) else { return }
      if let content {
        await activity.update(content)
      } else {
        await activity.end(nil, dismissalPolicy: .immediate)
      }
    }

    func start() {
      for old in Session.activities {
        Task { await Self.write(id: old.id) }
      }
      PhoneActions.shared.publish = { [weak self] downloading, state in
        self?.present(downloading, state)
      }
    }

    func activate() {
      for (kind, state) in pending { present(kind, state) }
    }

    private func makeState(_ kind: Bool, _ status: PhoneActions.Status)
      -> MediaActivity.ContentState
    {
      let concealed = UserDefaults.standard.bool(forKey: "hideLiveTitles")
      loadPoster(concealed ? nil : status.poster, for: kind)
      let title = concealed ? (kind ? "本机下载" : "本机播放") : status.title
      var state = MediaActivity.ContentState(
        title: title, detail: status.detail, phase: status.phase, metric: status.metric,
        summary: status.summary, progress: status.progress, paused: status.paused,
        poster: covers[kind])
      if state.poster != nil, (try? JSONEncoder().encode(state).count) ?? Int.max > 3950 {
        state.poster = nil
      }
      return state
    }

    private func present(_ kind: Bool, _ status: PhoneActions.Status?) {
      pending[kind] = status
      let defaults = UserDefaults.standard
      guard let status, defaults.object(forKey: "liveActivities") as? Bool != false,
        ActivityAuthorizationInfo().areActivitiesEnabled
      else {
        loadPoster(nil, for: kind)
        hidden.remove(kind)
        last[kind] = nil
        sent[kind] = nil
        updates.removeValue(forKey: kind)?.cancel()
        if let activity = current.removeValue(forKey: kind) {
          Task { await Self.write(id: activity.id) }
        }
        return
      }
      if current[kind]?.activityState == .dismissed { hidden.insert(kind) }
      guard !hidden.contains(kind) else {
        loadPoster(nil, for: kind)
        return
      }
      let state = makeState(kind, status)
      let content = ActivityContent(
        state: state, staleDate: Date().addingTimeInterval(kind ? 180 : 600),
        relevanceScore: kind ? 40 : 90)
      if let activity = current[kind] {
        let previous = last[kind]
        let elapsed = Date().timeIntervalSince(sent[kind] ?? .distantPast)
        guard
          previous?.phase != state.phase || previous?.title != state.title
            || previous?.poster != state.poster
            || (elapsed > 4 && previous != state) || elapsed > 90
        else { return }
        updates[kind]?.cancel()
        updates[kind] = Task {
          if !Task.isCancelled { await Self.write(id: activity.id, content: content) }
        }
      } else {
        guard UIApplication.shared.applicationState == .active else { return }
        do {
          current[kind] = try Session.request(
            attributes: MediaActivity(downloading: kind), content: content)
        } catch { return }
      }
      last[kind] = state
      sent[kind] = Date()
    }
  }
#endif
