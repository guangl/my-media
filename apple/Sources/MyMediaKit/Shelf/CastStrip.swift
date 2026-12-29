import MyMediaUI
import SwiftUI

extension Favorite {
  var favoritePortrait: ActressPortrait? {
    guard kind == "person", tmdbPersonID.isEmpty, !castInitial.isEmpty else { return nil }
    return .favoriteName(name)
  }

  var castInitial: String {
    String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(1))
  }
}

// Resolve the source links once for the entire strip, including actors with multiple roles.
struct CreditIndex {
  private struct FieldName: Hashable {
    let field: String
    let name: String
  }
  private struct Identity: Hashable {
    let kind: String
    let id: String
    let fallback: String

    init(_ person: Favorite) {
      kind = person.kind
      id = kind == "character" ? person.bangumiCharacterID : person.tmdbPersonID
      fallback = id.isEmpty ? person.name.lowercased() : ""
    }
  }

  private(set) var people: [Favorite] = []
  private var fields: [Identity: [String]] = [:]
  private var parts: [String: [String]] = [:]
  var cast: [Favorite] { people.filter { $0.kind == "person" } }

  init(_ item: Clip) {
    let names = Favorite.roles.map { ($0, Favorite.names(item, $0)) }
    let links = item.creditLinks.filter { !item.locked.contains($0.field) }
    let lookup = Dictionary(grouping: links) { FieldName(field: $0.field, name: $0.name) }
    for (field, values) in names {
      for name in values {
        let key = FieldName(field: field, name: name)
        if let matches = lookup[key] {
          for match in matches { add(match.target, field: field) }
        } else {
          var entry = Favorite()
          entry.kind = field == "characters" ? "character" : "person"
          entry.name = name
          add(entry, field: field)
        }
      }
    }
    guard item.provider == "tmdb", !item.locked.contains("characters") else { return }
    let values = Dictionary(uniqueKeysWithValues: names)
    let actors = Set(values["actors"] ?? [])
    let characters = Set(values["characters"] ?? [])
    for row in links where row.field == "actors" && actors.contains(row.name) {
      guard let part = row.character, characters.contains(part),
        parts[row.id]?.contains(part) != true
      else { continue }
      parts[row.id, default: []].append(part)
    }
  }

  private mutating func add(_ person: Favorite, field: String) {
    let key = Identity(person)
    if fields[key] == nil { people.append(person) }
    if fields[key]?.last != field { fields[key, default: []].append(field) }
  }

  func label(for person: Favorite) -> String {
    fields[Identity(person), default: []].compactMap { Favorite.labels[$0] }.joined(
      separator: " / ")
  }

  func castRole(_ person: Favorite) -> String {
    if let characters = parts[person.tmdbPersonID] {
      let suffix = "(voice)"
      return characters.map { character in
        let title = character.trimmingCharacters(in: .whitespacesAndNewlines)
        guard title.lowercased().hasSuffix(suffix) else { return "饰 " + title }
        let role = title.dropLast(suffix.count).trimmingCharacters(in: .whitespaces)
        return role.isEmpty ? "配音" : "配音 · " + role
      }.joined(separator: "、")
    }
    return label(for: person)
  }
}

extension PersonCandidate {
  static func uniqueID(_ name: String, in candidates: [PersonCandidate]) -> String? {
    func key(_ value: String) -> String { value.filter { !$0.isWhitespace }.lowercased() }
    let target = key(name)
    guard !target.isEmpty else { return nil }
    let matches = candidates.filter { key($0.name) == target || key($0.original) == target }
    return matches.count == 1 ? matches.first?.id : nil
  }
}

struct CastStrip: View {
  @State private var limit = 12
  let store: ShelfStore
  let item: Clip

  var body: some View {
    let credits = CreditIndex(item)
    let actresses = item.actressCredits
    let credited = Set(
      actresses.map(\.name) + (actresses.isEmpty ? [] : Favorite.names(item, "actresses")))
    let people = credits.cast.filter { !credited.contains($0.name) }
    if !actresses.isEmpty || !people.isEmpty {
      ScrollView(.horizontal, showsIndicators: false) {
        LazyHStack(alignment: .top, spacing: 14) {
          ForEach(actresses) { actress in
            ActressLink(store: store, actress: actress) {
              CastCard(
                client: store.client, person: actress.person, role: "女优",
                liked: store.data.favorites.contains(where: actress.person.matchesIdentity),
                actressPortrait: .identity(actress.id))
            }.buttonStyle(MediaCardButtonStyle())
          }
          ForEach(Array(people.prefix(limit).enumerated()), id: \.element) { index, person in
            NavigationLink {
              CreditProfile(store: store, person: person)
            } label: {
              CastCard(
                client: store.client, person: person, role: credits.castRole(person),
                liked: store.data.favorites.contains(where: person.matchesIdentity))
            }.buttonStyle(MediaCardButtonStyle())
              .onAppear { if index >= limit - 2 && limit < people.count { limit += 12 } }
              #if os(macOS)
                .onHover { inside in
                  if inside && index >= limit - 3 && limit < people.count { limit += 12 }
                }
              #endif
          }
        }.padding(.vertical, 6)
      }
    }
    if item.provider == "bangumi" && !item.externalID.isEmpty {
      NavigationLink("查看 Bangumi 角色与声优") {
        CharacterCast(store: store, id: item.externalID, title: item.title)
      }
    }
  }
}

struct CastCard: View {
  let client: PlaybackClient
  let person: Favorite
  let role: String
  let liked: Bool
  var actressPortrait: ActressPortrait?
  #if os(macOS)
    private let diameter: CGFloat = 102
  #else
    @ScaledMetric(relativeTo: .body) private var textWidth: CGFloat = 108
    private let diameter: CGFloat = 80
  #endif
  private var portraitRadius: CGFloat {
    #if os(iOS)
      14
    #else
      diameter / 2
    #endif
  }
  private var tint: Color {
    #if os(iOS)
      return .white.opacity(0.1)
    #else
      return .secondary.opacity(0.12)
    #endif
  }
  var body: some View {
    VStack(spacing: 8) {
      RoundedRectangle(cornerRadius: portraitRadius).fill(tint.gradient)
        .overlay {
          #if os(iOS)
            Image(systemName: "movieclapper").font(.title).foregroundStyle(.secondary)
          #else
            Text(person.castInitial).font(.title.weight(.medium)).foregroundStyle(.secondary)
          #endif
          CastPhoto(client: client, person: person, actressPortrait: actressPortrait)
        }
        .frame(width: diameter, height: diameter).clipShape(.rect(cornerRadius: portraitRadius))
        .overlay(alignment: .bottomTrailing) {
          if liked {
            Image(systemName: "heart.fill").foregroundStyle(.tint)
              .padding(4).background(.regularMaterial, in: Circle())
              .accessibilityLabel("已收藏")
          }
        }
      #if os(iOS)
        VStack(spacing: 4) {
          Text(person.name).font(.subheadline.weight(.medium)).lineLimit(2, reservesSpace: true)
          if !role.isEmpty {
            Text(role).font(.footnote).foregroundStyle(.secondary).lineLimit(3, reservesSpace: true)
          }
        }.fixedSize(horizontal: false, vertical: true)
      #else
        VStack(spacing: 4) {
          Text(person.name).font(.headline).lineLimit(2, reservesSpace: true)
          if !role.isEmpty {
            Text(role).font(.subheadline).foregroundStyle(.secondary).lineLimit(
              2, reservesSpace: true)
          }
        }.fixedSize(horizontal: false, vertical: true)
      #endif
    }
    #if os(iOS)
      .frame(width: min(180, max(108, textWidth)))
    #else
      .frame(width: 148)
      .help(role.isEmpty ? person.name : person.name + "\n" + role)
    #endif
    .multilineTextAlignment(.center)
    .contentShape(Rectangle()).accessibilityElement(children: .combine)
  }
}

struct PersonAvatar: View {
  let client: PlaybackClient
  let person: Favorite
  let portrait: ActressPortrait?
  let size: CGFloat
  @Environment(\.cinemaStyle) private var style
  @Environment(\.colorScheme) private var scheme

  var body: some View {
    let accent = Cinema.link(style.tint, scheme: scheme)
    Circle()
      .fill(
        LinearGradient(
          colors: [accent.opacity(0.38), accent.opacity(0.08)],
          startPoint: .topLeading, endPoint: .bottomTrailing)
      )
      .frame(width: size, height: size)
      .overlay {
        Text(person.castInitial).font(.system(size: size * 0.4, weight: .medium)).foregroundStyle(
          .primary)
        CastPhoto(client: client, person: person, actressPortrait: portrait)
      }
      .clipShape(Circle())
      .overlay { Circle().strokeBorder(.primary.opacity(0.12), lineWidth: 1) }
      .accessibilityHidden(true)
  }
}

struct CastPhoto: View {
  let client: PlaybackClient
  let person: Favorite
  var actressPortrait: ActressPortrait?
  @State private var photo: URL?

  private struct Request: Hashable {
    let person: Favorite
    let actress: ActressPortrait?
    let address: String
  }

  var body: some View {
    MediaArtwork(url: photo, pixels: 320) { phase in
      if let image = phase.image {
        image.resizable().scaledToFill()
      }
    }
    .task(id: Request(person: person, actress: actressPortrait, address: client.address)) {
      photo = nil
      if let actressPortrait {
        let record: PortraitRecord? = try? await client.directoryRecord(
          at: actressPortrait.url(for: client))
        if let record, !Task.isCancelled { photo = client.portraitURL(record.photo) }
        return
      }
      let character = !person.bangumiCharacterID.isEmpty
      var id = character ? person.bangumiCharacterID : person.tmdbPersonID
      if id.isEmpty && person.kind == "person" && !person.name.isEmpty {
        guard let matches: [PersonCandidate] = try? await client.directory(name: person.name),
          let match = PersonCandidate.uniqueID(person.name, in: matches)
        else { return }
        id = match
      }
      guard !id.isEmpty, !Task.isCancelled else { return }
      let record: PortraitRecord? = try? await client.directory(
        id: id, resource: character ? .characters : .people)
      if let record, !Task.isCancelled { photo = client.portraitURL(record.photo) }
    }
  }

  private struct PortraitRecord: Decodable {
    let photo: String
  }
}
