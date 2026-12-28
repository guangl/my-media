import Foundation

enum PersonRole: String, Sendable {
  case director, actor, actress

  var label: String {
    switch self {
    case .director: "导演"
    case .actor: "演员"
    case .actress: "女优"
    }
  }

  static func choices(for kind: SubscriptionKind) -> [Self] {
    switch kind {
    case .movie: [.director, .actor]
    case .series: [.actor]
    case .avCode: [.actress]
    default: []
    }
  }
}

struct SubscriptionPerson: Decodable, Identifiable, Hashable, Sendable {
  let ref: String
  let name: String
  let hint: String
  var id: String { ref }

  var sourceLabel: String {
    let parts = ref.split(separator: ":", maxSplits: 1)
    guard parts.count == 2 else { return ref }
    let provider = parts[0] == "javdb" ? "JavDB" : parts[0].uppercased()
    return provider + " #" + parts[1]
  }
}

struct PersonRule: Decodable, Identifiable, Sendable {
  let key: String
  let kind: String
  let role: String
  let ref: String
  let name: String
  let enabled: Bool
  let checkedAt: Double
  let added: Int
  let error: String
  var creditFilter: String?
  var includeFC2: Bool?

  enum CodingKeys: String, CodingKey {
    case key, kind, role, ref, name, enabled, added, error, creditFilter, includeFC2
    case checkedAt = "at"
  }

  var id: String { key }
  var scope: PersonScope? {
    guard let media = SubscriptionKind(rawValue: kind), let credit = PersonRole(rawValue: role)
    else { return nil }
    return PersonScope(kind: media, role: credit)
  }
}

extension SubscriptionShow {
  var isFC2Credit: Bool {
    kind == "av" && (ref?.hasPrefix("av:FC2-") == true || title.hasPrefix("FC2-"))
  }
}

extension SubscriptionSnapshot {
  var visiblePeople: [PersonRule] {
    (people ?? []).filter { kinds.contains($0.kind) && $0.scope != nil }
  }
}

/// A provider can credit one person as both actor and director or use the same
/// numeric ID for film and television. Keep all three parts of the identity.
struct PersonScope: Hashable, Sendable {
  let kind: SubscriptionKind
  let role: PersonRole

  init?(kind: SubscriptionKind, role: PersonRole) {
    guard PersonRole.choices(for: kind).contains(role) else { return nil }
    self.kind = kind
    self.role = role
  }

  func rule(for person: SubscriptionPerson, in snapshot: SubscriptionSnapshot) -> PersonRule? {
    snapshot.visiblePeople.first { $0.scope == self && $0.ref == person.ref }
  }

  func search(_ input: String) -> SubscriptionRequest? {
    let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty else { return nil }
    return .init(kind: kind.rawValue, query: text, operation: "search", role: role.rawValue)
  }

  func works(_ person: SubscriptionPerson, includeFC2: Bool = false) -> SubscriptionRequest {
    .init(
      kind: kind.rawValue, operation: "works", role: role.rawValue, ref: person.ref,
      includeFC2: kind == .avCode && includeFC2 ? true : nil)
  }

  func follow(_ person: SubscriptionPerson, includeFC2: Bool = false) -> SubscriptionRequest {
    .init(
      kind: kind.rawValue, operation: "follow", role: role.rawValue, ref: person.ref,
      name: person.name, includeFC2: kind == .avCode && includeFC2 ? true : nil)
  }

  func candidates(_ shows: [SubscriptionShow]) -> [SubscriptionCandidate] {
    var seen = Set<SubscriptionID>()
    return shows.compactMap { show in
      guard show.kind == kind.rawValue, show.ref?.isEmpty == false,
        !show.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
        kind != .series || (1...999).contains(show.season ?? 0),
        let id = show.identifier(for: kind), seen.insert(id).inserted
      else { return nil }
      return SubscriptionCandidate(id: id, show: show)
    }
  }
}
