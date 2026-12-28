import Foundation
import Observation

/// Service keys are opaque and only exist after saving. A discovery result
/// identifies a work by provider and, for series, by the requested season.
enum SubscriptionID: Hashable, Sendable {
  case provider(SubscriptionKind, String, Int)
  case legacy(SubscriptionKind, Int, Int)
}

extension SubscriptionShow {
  func identifier(for kind: SubscriptionKind) -> SubscriptionID? {
    let seasonKey = kind == .series ? season ?? 1 : 0
    if kind.usesMediaSearch, let ref, !ref.isEmpty {
      return .provider(kind, ref, seasonKey)
    }
    guard kind != .avCode, bgm > 0 else { return nil }
    return .legacy(kind, bgm, seasonKey)
  }

  var detail: String { detail(includingSource: true) }

  func detail(includingSource: Bool) -> String {
    var parts = [String]()
    if kind != SubscriptionKind.avCode.rawValue, let year, year > 0 { parts.append(String(year)) }
    if kind == SubscriptionKind.series.rawValue, let season, season > 0 {
      parts.append("第 \(season) 季")
      if total > 0 { parts.append("共 \(total) 集") }
    }
    if includingSource, let source, !source.isEmpty { parts.append(source) }
    return parts.joined(separator: " · ")
  }
}

struct SubscriptionCandidate: Identifiable, Sendable {
  let id: SubscriptionID
  let show: SubscriptionShow
}

struct MediaSubscriptionQuery: Equatable, Sendable {
  let kind: SubscriptionKind
  let text: String
  let season: Int?

  static func seasonNumber(_ value: String) -> Int? {
    guard let number = Int(value), (1...999).contains(number) else { return nil }
    return number
  }

  init?(kind: SubscriptionKind, text: String, season: String) {
    let query = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !query.isEmpty, kind.usesMediaSearch else { return nil }
    self.kind = kind
    self.text = query
    if kind == .series {
      guard let number = Self.seasonNumber(season) else { return nil }
      self.season = number
    } else {
      self.season = nil
    }
  }

  var request: SubscriptionRequest {
    .init(kind: kind.rawValue, query: text, season: season)
  }

  func candidates(_ results: [SubscriptionShow]) -> [SubscriptionCandidate] {
    var seen = Set<SubscriptionID>()
    return results.compactMap { show in
      guard show.kind == kind.rawValue,
        !show.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
        kind != .series || (show.season ?? 1) == season,
        let id = show.identifier(for: kind), seen.insert(id).inserted
      else { return nil }
      return SubscriptionCandidate(id: id, show: show)
    }
  }
}

@MainActor @Observable final class MediaSubscriptionLookup {
  private(set) var pending: Task<Void, Never>?
  private(set) var results = [SubscriptionCandidate]()
  private(set) var noMatches = false
  var message = ""

  func cancel() {
    pending?.cancel()
    pending = nil
  }

  func reset() {
    cancel()
    results = []
    noMatches = false
    message = ""
  }

  func submit(
    _ query: MediaSubscriptionQuery,
    find: @escaping @MainActor (SubscriptionRequest) async throws -> [SubscriptionShow]
  ) {
    guard pending == nil else { return }
    reset()
    pending = Task {
      do {
        try Task.checkCancellation()
        let shows = try await find(query.request)
        // A cancelled read may still complete if another view shares the request.
        try Task.checkCancellation()
        results = query.candidates(shows)
        if results.isEmpty {
          noMatches = true
          message = query.kind == .avCode ? "没有匹配的番号" : "没有匹配的作品"
        }
      } catch {
        guard !Task.isCancelled else { return }
        message = error.localizedDescription
      }
      pending = nil
    }
  }
}
