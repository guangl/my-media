import MyMediaUI
import SwiftUI

extension Favorite {
  var castInitial: String {
    String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(1))
  }

  static func castMembers(_ item: Clip) -> [Self] {
    people(item).filter { $0.kind == "person" }
  }

  func castRole(_ item: Clip) -> String {
    let characters = counterparts(item).map(\.name)
    if kind == "person" && !characters.isEmpty {
      let suffix = "(voice)"
      return characters.map { character in
        let title = character.trimmingCharacters(in: .whitespacesAndNewlines)
        guard title.lowercased().hasSuffix(suffix) else { return "饰 " + title }
        let role = title.dropLast(suffix.count).trimmingCharacters(in: .whitespaces)
        return role.isEmpty ? "配音" : "配音 · " + role
      }.joined(separator: "、")
    }
    return credits(item).compactMap { Self.labels[$0] }.joined(separator: " / ")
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
  let store: ShelfStore
  let item: Clip

  var body: some View {
    let people = Favorite.castMembers(item)
    if !people.isEmpty {
      ScrollView(.horizontal, showsIndicators: false) {
        LazyHStack(alignment: .top, spacing: 14) {
          ForEach(people, id: \.self) { person in
            NavigationLink {
              CreditProfile(store: store, person: person)
            } label: {
              CastCard(
                client: store.client, person: person, role: person.castRole(item),
                liked: store.data.favorites.contains(where: person.matchesIdentity))
            }.buttonStyle(.plain)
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
  @State private var photo: URL?
  #if os(macOS)
    private let diameter: CGFloat = 102
  #else
    private let diameter: CGFloat = 64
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
          if let photo {
            MediaArtwork(url: photo, pixels: 256) { phase in
              if let image = phase.image {
                image.resizable().scaledToFill()
              }
            }
          }
        }
        .frame(width: diameter, height: diameter).clipShape(.rect(cornerRadius: portraitRadius))
        .overlay(alignment: .bottomTrailing) {
          if liked {
            Image(systemName: "heart.fill").foregroundStyle(Cinema.accent)
              .padding(4).background(.regularMaterial, in: Circle())
              .accessibilityLabel("已收藏")
          }
        }
      #if os(iOS)
        Text(person.name).font(.footnote.weight(.medium)).lineLimit(2)
        Text(role).font(.caption).foregroundStyle(.secondary).lineLimit(2)
      #else
        Text(person.name).font(.headline).lineLimit(2)
        Text(role).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
      #endif
    }
    .frame(width: diameter + 16).multilineTextAlignment(.center)
    .contentShape(Rectangle()).accessibilityElement(children: .combine)
    .task(id: person) {
      let character = !person.bangumiCharacterID.isEmpty
      var id = character ? person.bangumiCharacterID : person.tmdbPersonID
      photo = nil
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
