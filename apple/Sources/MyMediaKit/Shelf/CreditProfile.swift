import SwiftUI

extension Favorite {
  var displayName: String {
    if !bangumiCharacterID.isEmpty { return "\(name) · Bangumi #\(bangumiCharacterID)" }
    return tmdbPersonID.isEmpty ? name : "\(name) · TMDB #\(tmdbPersonID)"
  }

  func matchesIdentity(_ other: Self) -> Bool {
    guard kind == other.kind else { return false }
    if kind == "work" { return itemID == other.itemID }
    if kind == "character" && (!bangumiCharacterID.isEmpty || !other.bangumiCharacterID.isEmpty) {
      return bangumiCharacterID == other.bangumiCharacterID
    }
    if kind == "person" && (!tmdbPersonID.isEmpty || !other.tmdbPersonID.isEmpty) {
      return tmdbPersonID == other.tmdbPersonID
    }
    return name.lowercased() == other.name.lowercased()
  }

  var lookupURL: URL? {
    if kind == "character" {
      return URL(string: "https://bgm.tv/mono_search/")?.appending(component: name).appending(
        queryItems: [URLQueryItem(name: "cat", value: "crt")])
    }
    guard kind == "person", let id = UInt64(tmdbPersonID), id > 0, String(id) == tmdbPersonID
    else { return nil }
    return URL(string: "https://www.themoviedb.org/person/")?.appending(component: tmdbPersonID)
  }

  static func matches(_ search: String, group: String, clips: [Clip]) -> [Self] {
    guard ["person", "character"].contains(group), !search.isEmpty else { return [] }
    var seen = Set<String>()
    return clips.flatMap { Self.people($0) }.filter {
      $0.kind == group && $0.name.localizedStandardContains(search)
        && seen.insert($0.displayName.lowercased()).inserted
    }.sorted { first, second in
      let left = first.name.caseInsensitiveCompare(search) == .orderedSame
      let right = second.name.caseInsensitiveCompare(search) == .orderedSame
      return left == right ? first.displayName < second.displayName : left
    }
  }

  static let roles = ["actors", "directors", "voices", "characters"]
  static let labels = ["actors": "演员", "directors": "导演", "voices": "声优", "characters": "角色"]
  static func names(_ item: Clip, _ field: String) -> [String] {
    item.detail(field).components(separatedBy: CharacterSet(charactersIn: "、,，;；/\n"))
      .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
  }

  func credits(_ item: Clip) -> [String] {
    let linked = !tmdbPersonID.isEmpty || !bangumiCharacterID.isEmpty
    let rows = linked ? item.creditLinks : []
    return Self.roles.filter { field in
      if linked {
        return rows.contains { row in
          row.field == field && matchesIdentity(row.target)
            && Self.names(item, field).contains(row.name)
            && !item.locked.contains(field)
        }
      }
      return (field == "characters") == (kind == "character")
        && Self.names(item, field).contains { $0.caseInsensitiveCompare(name) == .orderedSame }
    }
  }
}

struct CreditProfile: View {
  let store: ShelfStore
  let person: Favorite
  var fetchPage:
    (@MainActor (Mymedia_V1_CatalogRequest) async throws -> Mymedia_V1_CatalogResponse)?
  @State private var pages = CatalogPages()
  @State private var filtering = false
  @State private var loadedFilters: [String] = []
  @State private var role = ""
  @State var year = ""
  @State var minRating = ""
  @State private var kind = ""
  @State private var retry = 0
  @State private var failed = false
  @State private var loading = true
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 24) {
        HStack(spacing: 20) {
          CastCard(client: store.client, person: person, role: "", liked: false)
          VStack(alignment: .leading, spacing: 12) {
            if person.kind == "person" {
              let liked = store.data.favorites.contains(where: person.matchesIdentity)
              Button(liked ? "取消收藏" : "收藏演职员", systemImage: liked ? "heart.fill" : "heart") {
                Task { await store.change(liked ? "unfavorite" : "favorite", favorite: person) }
              }.buttonStyle(.bordered)
            }
            if !person.bangumiCharacterID.isEmpty {
              NavigationLink("Bangumi 角色档案") {
                CharacterDetails(store: store, id: person.bangumiCharacterID, name: person.name)
              }
            } else if person.kind == "character" {
              NavigationLink("查询 Bangumi 角色档案") {
                CharacterSearch(store: store, name: person.name)
              }
            }
            if let url = person.lookupURL {
              let title =
                person.kind == "character"
                ? "在 Bangumi 搜索" : "在 TMDB 查看人物"
              Link(destination: url) { Label(title, systemImage: "arrow.up.right") }
                .foregroundStyle(.secondary)
            }
          }.buttonStyle(.plain)
        }
        HStack {
          Text(person.kind == "person" ? "参与作品" : "登场作品").font(.title2.bold())
          Spacer()
          if person.kind == "person" {
            Picker("职务", selection: $role) {
              Text("全部职务").tag("")
              ForEach(Favorite.roles.dropLast(), id: \.self) { key in
                Text(Favorite.labels[key] ?? key).tag(key)
              }
            }.labelsHidden().fixedSize()
          }
          Button("筛选作品", systemImage: "slider.horizontal.3") { filtering.toggle() }
            .labelStyle(.iconOnly).popover(isPresented: $filtering) {
              Form {
                TextField("年份", text: $year, prompt: Text("不限"))
                Picker("最低评分", selection: $minRating) {
                  Text("不限").tag("")
                  ForEach(1...10, id: \.self) { Text("\($0) 分").tag(String($0)) }
                }
                Picker("类型", selection: $kind) {
                  Text("全部").tag("")
                  Text("电影").tag("movie")
                  Text("电视剧").tag("series")
                  Text("番剧").tag("anime")
                  Text("纪录片").tag("documentary")
                }
                Button("清除筛选") {
                  year = ""
                  minRating = ""
                  kind = ""
                  role = ""
                }
              }.formStyle(.grouped).frame(width: 300, height: 250).presentationCompactAdaptation(
                .popover)
            }
        }
        if !pages.items.isEmpty || (!loading && !failed) {
          CreditRows(
            client: store.client, person: person, role: role,
            items: pages.items.filter { kind.isEmpty || $0.libraryKind == kind }, loading: loading)
        }
        if failed {
          Button("重新加载") { retry += 1 }
        } else if loading {
          ProgressView().frame(maxWidth: .infinity)
        }
      }.padding(24).frame(maxWidth: .infinity, alignment: .leading)
    }.navigationTitle(person.displayName)
      .mediaPanelTheme()
      .task(id: [String(retry), year, minRating, person.displayName]) {
        let filters = [year, minRating, person.displayName]
        if loadedFilters != filters {
          pages = CatalogPages()
          loadedFilters = filters
        } else if !failed && !loading && pages.next.isEmpty {
          return
        }
        loading = true
        failed = false
        let query = CatalogQuery(
          library: "", search: person.name, filter: "", allLibraries: true, group: person.kind)
        var rules = CatalogRules()
        rules["year"] = year
        rules["minRating"] = minRating
        guard rules.valid else {
          loading = false
          failed = true
          return
        }
        var request = query.request(after: "")
        request.criteria = rules.values.map { key, value in
          .with { field in
            field.key = key
            field.value = value
          }
        }
        do {
          repeat {
            try Task.checkCancellation()
            let cursor = pages.next
            request.after = cursor
            let page: Mymedia_V1_CatalogResponse
            if let fetchPage {
              page = try await fetchPage(request)
            } else {
              page = try await StatusClient.client(store.client.address).catalog(
                request: request
              ).result.get()
            }
            try Task.checkCancellation()
            if cursor.isEmpty { pages.receive(page) } else { pages.append(page, after: cursor) }
          } while !pages.next.isEmpty
        } catch {
          if Task.isCancelled { return }
          failed = true
        }
        loading = false
      }
  }
}

extension Favorite {
  func counterparts(_ item: Clip) -> [Favorite] {
    guard item.provider == "tmdb", !item.locked.contains("actors"),
      !item.locked.contains("characters")
    else { return [] }
    var result: [Favorite] = []
    for row in item.creditLinks where row.field == "actors" {
      guard let character = row.character, !character.isEmpty,
        Self.names(item, "characters").contains(character),
        Self.names(item, "actors").contains(row.name)
      else { continue }
      if kind == "character" && bangumiCharacterID.isEmpty && character == name {
        if !result.contains(row.target) { result.append(row.target) }
      } else if kind == "person" && matchesIdentity(row.target) {
        var entry = Favorite()
        entry.kind = "character"
        entry.name = character
        if !result.contains(entry) { result.append(entry) }
      }
    }
    return result
  }
}

struct CreditRows: View {
  let client: PlaybackClient
  let person: Favorite
  let role: String
  let items: [Clip]
  var loading = false
  static func groups(_ items: [Clip]) -> [[Clip]] {
    var indices = [String: Int]()
    var groups = [[Clip]]()
    for item in items {
      let key = item.workKey.isEmpty ? "item:" + item.id : "work:" + item.workKey
      if let index = indices[key] {
        groups[index].append(item)
      } else {
        indices[key] = groups.count
        groups.append([item])
      }
    }
    return groups
  }

  var body: some View {
    let matches = items.filter { item in
      let roles = person.credits(item)
      return role.isEmpty ? !roles.isEmpty : roles.contains(role)
    }
    if matches.isEmpty && !loading {
      ContentUnavailableView("暂无匹配作品", systemImage: "film")
    }
    LazyVGrid(
      columns: [GridItem(.adaptive(minimum: 145), spacing: 16, alignment: .top)], spacing: 22
    ) {
      ForEach(Self.groups(matches), id: \.first?.id) { group in
        if let item = group.first { tile(item, group: group) }
      }
    }
  }

  private func tile(_ item: Clip, group: [Clip]) -> some View {
    let labels = Set(group.flatMap { person.credits($0) }.compactMap { Favorite.labels[$0] })
      .sorted()
    let others = Set(group.flatMap { person.counterparts($0) }).sorted {
      $0.displayName < $1.displayName
    }
    return VStack(alignment: .leading, spacing: 5) {
      NavigationLink {
        ClipDetail(client: client, library: item.libraryID, clip: item)
      } label: {
        VStack(alignment: .leading, spacing: 6) {
          PosterCover(client: client, clip: item).overlay(alignment: .topLeading) {
            if item.favorite {
              Image(systemName: "heart.fill").foregroundStyle(.white).padding(8).background(
                .black.opacity(0.6), in: Circle()
              ).padding(6)
            }
          }
          Text(item.series.isEmpty ? item.title : item.series).font(.headline).lineLimit(2)
          Text(
            ([String(item.detail("date").prefix(4)), item.detail("rating")] + labels)
              .filter { !$0.isEmpty }.joined(separator: " · ")
          ).font(.subheadline).foregroundStyle(.secondary)
        }
      }.buttonStyle(.plain)
      ForEach(others, id: \.self) { other in
        NavigationLink {
          CreditProfile(store: ShelfStore.shared(client), person: other)
        } label: {
          Text((other.kind == "character" ? "饰演 · " : "饰演者 · ") + other.displayName)
            .font(.subheadline)
        }.buttonStyle(.plain).foregroundStyle(.tint)
      }
    }
  }
}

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

private struct CastCard: View {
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
