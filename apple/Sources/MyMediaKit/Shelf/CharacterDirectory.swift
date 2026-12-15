import Foundation
import SwiftUI

enum CreditResource: String {
  case people = "api/people"
  case characters = "api/characters"
  case cast = "api/characters/subject"
}

struct CreditLink: Decodable, Identifiable {
  struct Actor: Decodable, Identifiable {
    let id, name: String
  }

  let id, name, role: String
  let actors: [Actor]?
  let character: String?

  var field: String { actors == nil ? role : "characters" }
  var target: Favorite {
    .with {
      $0.name = name
      if actors != nil {
        $0.kind = "character"
        $0.bangumiCharacterID = id
      } else {
        $0.kind = "person"
        $0.tmdbPersonID = id
      }
    }
  }
}

extension Mymedia_V1_CatalogItem {
  var creditLinks: [CreditLink] {
    let data = detail("_credits")
    guard !data.isEmpty,
      let rows = try? JSONDecoder().decode([CreditLink].self, from: Data(data.utf8))
    else { return [] }
    return rows.filter {
      ($0.actors == nil ? provider == "tmdb" : provider == "bangumi")
        && !$0.id.isEmpty && $0.id.utf8.allSatisfy({ (48...57).contains($0) })
    }
  }
}

struct CharacterCandidate: Decodable, Identifiable {
  let id, name, summary: String
  let aliases: [String]
}

struct CharacterArchive: Decodable, Identifiable {
  struct Appearance: Decodable, Identifiable {
    let id, title, role, episodes, itemId: String
  }

  struct Performer: Decodable {
    let id, name, work, title, role: String
  }

  let id, name, summary, photo: String
  let aliases: [String]
  let works: [Appearance]
  let people: [Performer]

  var favorite: Favorite {
    .with {
      $0.kind = "character"
      $0.name = name
      $0.bangumiCharacterID = id
    }
  }
}

struct CharacterSearch: View {
  let store: ShelfStore
  let name: String

  private func search() async throws -> [CharacterCandidate] {
    try await store.client.directory(name: name, resource: .characters)
  }

  var body: some View {
    DirectoryPage(source: "Bangumi", load: search) { rows in
      List {
        if rows.isEmpty { Text("没有找到相关角色") }
        ForEach(rows) { row in
          NavigationLink {
            CharacterDetails(store: store, id: row.id, name: row.name)
          } label: {
            VStack(alignment: .leading) {
              Text(row.name + " · Bangumi #" + row.id)
              if !row.aliases.isEmpty { Text(row.aliases.joined(separator: "、")) }
              Text(row.summary).font(.caption).lineLimit(3)
            }
          }
        }
      }
    }.navigationTitle(name)
  }
}

struct CharacterDetails: View {
  let store: ShelfStore
  let id, name: String

  private func load() async throws -> CharacterArchive {
    try await store.client.directory(id: id, resource: .characters)
  }

  var body: some View {
    DirectoryPage(source: "Bangumi", load: load) { profile in
      CharacterRecord(store: store, profile: profile)
    }.navigationTitle(name)
  }
}

struct CharacterRecord: View {
  let store: ShelfStore
  let profile: CharacterArchive

  var body: some View {
    List {
      HStack {
        Portrait(url: store.client.portraitURL(profile.photo))
        VStack(alignment: .leading) {
          Text(profile.favorite.displayName).font(.headline)
          if !profile.aliases.isEmpty { Text(profile.aliases.joined(separator: "、")) }
        }
      }
      let liked = store.data.favorites.contains(where: profile.favorite.matchesIdentity)
      Button(liked ? "取消收藏此角色" : "收藏此角色", systemImage: liked ? "heart.fill" : "heart") {
        Task { await store.change(liked ? "unfavorite" : "favorite", favorite: profile.favorite) }
      }
      if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
      if !profile.summary.isEmpty { Text(profile.summary) }
      if let url = URL(string: "https://bgm.tv/character/")?.appending(component: profile.id) {
        Link("在 Bangumi 查看", destination: url)
      }
      Section("作品与登场记录") {
        if profile.works.isEmpty { Text("暂无登场记录") }
        ForEach(profile.works) { work in
          VStack(alignment: .leading) {
            Text(work.title)
            Text([work.role, work.episodes].filter { !$0.isEmpty }.joined(separator: " · ")).font(
              .caption)
          }
          if !work.itemId.isEmpty {
            NavigationLink("打开本地作品") {
              DirectoryPage(
                load: { await store.available([work.itemId]) },
                content: { items in
                  if let item = items.first {
                    ClipDetail(client: store.client, library: item.libraryID, clip: item)
                  } else {
                    Text("本地作品暂不可用")
                  }
                })
            }
          }
          NavigationLink("同作角色与声优") {
            CharacterCast(store: store, id: work.id, title: work.title)
          }
        }
      }
      Section("各版本配音与饰演") {
        if profile.people.isEmpty { Text("暂无演职员记录") }
        ForEach(Array(profile.people.enumerated()), id: \.offset) { _, actor in
          NavigationLink {
            PerformerLinks(store: store, name: actor.name, id: actor.id)
          } label: {
            VStack(alignment: .leading) {
              Text(actor.name)
              Text([actor.title, actor.role].filter { !$0.isEmpty }.joined(separator: " · ")).font(
                .caption)
            }
          }
        }
      }
    }
  }
}

struct CharacterCast: View {
  let store: ShelfStore
  let id, title: String

  private func load() async throws -> [CreditLink] {
    try await store.client.directory(id: id, resource: .cast)
  }

  var body: some View {
    DirectoryPage(source: "Bangumi", load: load) { cast in
      List {
        if cast.isEmpty { Text("暂无人物关系") }
        ForEach(cast) { role in
          Section(role.role) {
            NavigationLink(role.name) {
              CharacterDetails(store: store, id: role.id, name: role.name)
            }
            ForEach(role.actors ?? []) { actor in
              NavigationLink("饰演或配音 · " + actor.name) {
                PerformerLinks(store: store, name: actor.name, id: actor.id)
              }
            }
          }
        }
      }
    }.navigationTitle(title)
  }
}

private struct PerformerLinks: View {
  let store: ShelfStore
  let name, id: String
  var body: some View {
    List {
      if let url = URL(string: "https://bgm.tv/person/")?.appending(component: id) {
        Link("在 Bangumi 查看 · #" + id, destination: url)
      }
      NavigationLink("查询 TMDB 人物档案") { PersonSearch(store: store, name: name) }
      NavigationLink("按姓名查看本地作品") {
        CreditProfile(
          store: store,
          person: .with {
            $0.kind = "person"
            $0.name = name
          })
      }
    }.navigationTitle(name)
  }
}
