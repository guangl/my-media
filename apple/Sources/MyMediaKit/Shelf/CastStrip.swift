import SwiftUI

extension Favorite {
  var castInitial: String {
    String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(1))
  }

  func castRole(_ item: Clip) -> String {
    let characters = counterparts(item).map(\.name)
    if kind == "person" && !characters.isEmpty {
      return "饰 " + characters.joined(separator: "、")
    }
    return credits(item).compactMap { Self.labels[$0] }.joined(separator: " / ")
  }
}

struct CastStrip: View {
  let store: ShelfStore
  let item: Clip

  var body: some View {
    let people = Favorite.people(item)
    if !people.isEmpty {
      ScrollView(.horizontal, showsIndicators: false) {
        LazyHStack(alignment: .top, spacing: 14) {
          ForEach(people, id: \.self) { person in
            NavigationLink {
              CreditProfile(store: store, person: person)
            } label: {
              CastCard(
                client: store.client, person: person, role: person.castRole(item),
                liked: person.kind == "person"
                  && store.data.favorites.contains(where: person.matchesIdentity))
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
      let colors: [Color] = [.teal, .pink, .indigo, .purple, .blue]
      return colors[Int(person.name.unicodeScalars.first?.value ?? 0) % colors.count]
    #endif
  }
  var body: some View {
    VStack(spacing: 8) {
      RoundedRectangle(cornerRadius: portraitRadius).fill(tint.gradient)
        .overlay {
          #if os(iOS)
            Image(systemName: "movieclapper").font(.title).foregroundStyle(.secondary)
          #else
            Text(person.castInitial).font(.title.bold()).foregroundStyle(.white)
          #endif
          if let photo {
            AsyncImage(url: photo) { phase in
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
      let id = character ? person.bangumiCharacterID : person.tmdbPersonID
      guard !id.isEmpty, photo == nil else { return }
      let record: PortraitRecord? = try? await client.directory(
        id: id, resource: character ? .characters : .people)
      if let record, !Task.isCancelled { photo = client.portraitURL(record.photo) }
    }
  }

  private struct PortraitRecord: Decodable {
    let photo: String
  }
}
