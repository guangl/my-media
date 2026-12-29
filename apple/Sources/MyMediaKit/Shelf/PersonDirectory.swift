import Foundation
import MyMediaUI
import SwiftUI

struct PersonCandidate: Decodable, Identifiable {
  let id, name, original, knownFor, photo: String

  var subtitle: String {
    [original == name ? "" : original, knownFor, "TMDB #\(id)"]
      .filter { !$0.isEmpty }.joined(separator: " · ")
  }
}

struct PersonArchive: Decodable {
  let id, name, original, photo, birthday, birthplace, biography, url: String
  let aliases: [String]
  let works: [Credit]

  var favorite: Favorite {
    .with {
      $0.kind = "person"
      $0.name = name
      $0.tmdbPersonID = id
    }
  }

  struct Credit: Decodable {
    let id, title, kind, year, rating, role, character, itemId: String
    let favorite: Bool

    var subtitle: String {
      [
        kind == "movie" ? "电影" : "剧集", year, rating.isEmpty ? "" : "\(rating) 分", role,
        character,
      ].filter { !$0.isEmpty }.joined(separator: " · ")
    }
  }

  func filtered(year: String, minimum: Int, kind: String, collected: Bool) -> [Credit] {
    works.filter {
      $0.itemId.isEmpty != collected && (year.isEmpty || year == $0.year)
        && (kind.isEmpty || kind == $0.kind)
        && (minimum == 0 || (Double($0.rating) ?? 0) >= Double(minimum))
    }
  }
}

extension PlaybackClient {
  func directoryURL(name: String? = nil, id: String? = nil, resource: CreditResource = .people)
    throws -> URL
  {
    guard let base = URL(string: address), ["http", "https"].contains(base.scheme),
      base.host != nil
    else { throw URLError(.badURL) }
    let endpoint = base.appending(path: resource.rawValue)
    if let name, !name.isEmpty, id == nil {
      return endpoint.appending(queryItems: [URLQueryItem(name: "name", value: name)])
    }
    guard let id, name == nil, !id.isEmpty, id.utf8.allSatisfy({ (48...57).contains($0) })
    else { throw URLError(.badURL) }
    return endpoint.appending(component: id)
  }

  func portraitURL(_ path: String) -> URL? {
    guard path.hasPrefix("/images/posters/"), !path.contains(".."), let base = URL(string: address),
      ["http", "https"].contains(base.scheme), base.host != nil
    else { return nil }
    return base.appending(path: path.trimmingCharacters(in: CharacterSet(charactersIn: "/")))
  }

  func directory<Value: Decodable>(
    name: String? = nil, id: String? = nil, resource: CreditResource = .people
  ) async throws -> Value {
    try await directoryRecord(at: directoryURL(name: name, id: id, resource: resource))
  }

  func directoryRecord<Value: Decodable>(at url: URL) async throws -> Value {
    let request = URLRequest(url: url, timeoutInterval: 20)
    let (data, response) = try await URLSession.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode(Value.self, from: data)
  }
}

struct Portrait: View {
  let url: URL?
  var body: some View {
    AsyncImage(url: url) { phase in
      if let image = phase.image {
        image.resizable().scaledToFill()
      } else {
        Image(systemName: "person.crop.rectangle").font(.title).foregroundStyle(.secondary)
      }
    }.frame(width: 56, height: 80).clipped().clipShape(.rect(cornerRadius: 6))
      .accessibilityHidden(true)
  }
}

struct DirectoryPage<Value: Sendable, Content: View>: View {
  var source = "TMDB"
  let load: () async throws -> Value
  @ViewBuilder let content: (Value) -> Content
  @State private var value: Value?
  @State private var retry = 0
  @State private var failed = false

  var body: some View {
    Group {
      if let value {
        content(value)
      } else if failed {
        MediaEmptyState(
          "暂时无法获取资料", systemImage: "wifi.exclamationmark",
          description: Text("请检查网络和服务端的 \(source) 配置。")
        ) {
          Button("重试") { retry += 1 }
        }
      } else {
        MediaLoading("正在查询资料…")
      }
    }.task(id: retry) {
      guard value == nil else { return }
      failed = false
      do {
        let result = try await load()
        try Task.checkCancellation()
        value = result
      } catch {
        if !Task.isCancelled { failed = true }
      }
    }
  }
}

struct PersonSearch: View {
  private func search() async throws -> [PersonCandidate] {
    try await store.client.directory(name: name)
  }

  let store: ShelfStore
  let name: String

  var body: some View {
    DirectoryPage(load: search) { matches in
      List {
        if matches.isEmpty {
          MediaInlineState("没有找到相关人物", icon: "magnifyingglass")
        } else {
          Section("根据原名和代表作选择人物") {
            ForEach(matches) { candidate in
              NavigationLink {
                PersonDetails(store: store, id: candidate.id, name: candidate.name)
              } label: {
                HStack {
                  Portrait(url: store.client.portraitURL(candidate.photo))
                  VStack(alignment: .leading) {
                    Text(candidate.name)
                    Text(candidate.subtitle).font(.caption).foregroundStyle(.secondary)
                  }
                }
              }
            }
          }
        }
      }
    }.mediaPage().navigationTitle(name)
  }
}

struct PersonDetails: View {
  private func loadProfile() async throws -> PersonArchive {
    try await store.client.directory(id: id)
  }

  let store: ShelfStore
  let id: String
  let name: String
  var body: some View {
    DirectoryPage(load: loadProfile) {
      PersonFilmography(store: store, person: $0)
    }.mediaPage().navigationTitle(name)
  }
}

struct PersonFilmography: View {
  let store: ShelfStore
  let person: PersonArchive
  @State private var year = ""
  @State private var minimum = 0
  @State private var kind = ""

  var body: some View {
    List {
      Section {
        HStack {
          Portrait(url: store.client.portraitURL(person.photo))
          VStack(alignment: .leading) {
            Text(person.name).mediaSectionTitle()
            if person.original != person.name { Text(person.original) }
            Text(
              [person.birthday, person.birthplace].filter { !$0.isEmpty }.joined(separator: " · "))
          }
        }
        let liked = store.data.favorites.contains(where: person.favorite.matchesIdentity)
        Button(liked ? "取消收藏此人物" : "收藏此人物", systemImage: liked ? "heart.fill" : "heart") {
          Task {
            await store.change(liked ? "unfavorite" : "favorite", favorite: person.favorite)
          }
        }.buttonStyle(MediaButtonStyle(.capsule))
        if !store.message.isEmpty { ShelfSyncNotice(store: store) }
        if !person.aliases.isEmpty {
          DisclosureGroup("别名") { Text(person.aliases.joined(separator: "、")) }
        }
        if !person.biography.isEmpty {
          DisclosureGroup("人物简介") { Text(person.biography) }
        }
        if let url = URL(string: person.url), url.scheme == "https",
          url.host == "www.themoviedb.org"
        {
          Link("在 TMDB 查看", destination: url)
        }
      }
      DisclosureGroup("筛选参与作品") {
        Picker("年份", selection: $year) {
          Text("不限").tag("")
          ForEach(Set(person.works.map(\.year)).sorted(by: >).filter { !$0.isEmpty }, id: \.self) {
            Text($0).tag($0)
          }
        }
        Picker("最低评分", selection: $minimum) {
          Text("不限").tag(0)
          ForEach(1...10, id: \.self) { Text("\($0) 分").tag($0) }
        }
        MediaSettingRow("类型") {
          MediaFilterChips(
            "类型", selection: $kind,
            options: [.init("", "全部"), .init("movie", "电影"), .init("tv", "剧集")])
        }
      }
      credits(person, collected: true)
      credits(person, collected: false)
    }
  }

  private func credits(_ person: PersonArchive, collected: Bool) -> some View {
    let rows = person.filtered(year: year, minimum: minimum, kind: kind, collected: collected)
    return Section((collected ? "NAS 已收录" : "未匹配到本地作品") + "（\(rows.count)）") {
      ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
        let label = VStack(alignment: .leading) {
          Text((row.favorite ? "♥ " : "") + row.title)
          Text(row.subtitle).font(.caption).foregroundStyle(.secondary)
        }
        if collected {
          NavigationLink {
            DirectoryPage(
              load: { await store.available([row.itemId]) },
              content: { clips in
                if let clip = clips.first {
                  ClipDetail(client: store.client, library: clip.libraryID, clip: clip)
                } else {
                  MediaInlineState("暂时无法读取此作品", icon: "exclamationmark.circle")
                }
              })
          } label: {
            label
          }
        } else {
          label
        }
        if !row.character.isEmpty {
          NavigationLink("查看角色 · " + row.character) {
            CreditProfile(
              store: store,
              person: .with {
                $0.kind = "character"
                $0.name = row.character
              })
          }
        }
      }
    }
  }
}
