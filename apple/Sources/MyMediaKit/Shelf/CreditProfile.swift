import MyMediaAPI
import MyMediaUI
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

  func availableRoles(in items: [Clip]) -> [String] {
    let present = Set(items.flatMap { credits($0) })
    return Self.roles.filter { present.contains($0) }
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

// Keep the picker tags inside this view's body. Exposing their opaque SwiftUI
// types to an optimized hosting client can require unavailable tag metadata.
struct CreditFilterForm: View {
  @Binding var year: String
  @Binding var minRating: String
  @Binding var kind: String
  @Binding var role: String

  var body: some View {
    Form {
      TextField("年份", text: $year, prompt: Text("不限")).mediaField()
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
      }.buttonStyle(MediaButtonStyle(.inline))
    }.formStyle(.grouped).frame(width: 300, height: 250).presentationCompactAdaptation(
      .popover)
  }
}

struct CreditProfile: View {
  let store: ShelfStore
  let person: Favorite
  var actress: ActressCredit?
  var favoritePortrait: ActressPortrait?
  var fetchPage:
    (@MainActor (Mymedia_V1_CatalogRequest) async throws -> Mymedia_V1_CatalogResponse)?
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
  #else
    private var compact: Bool { false }
  #endif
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

  var filterForm: CreditFilterForm {
    CreditFilterForm(year: $year, minRating: $minRating, kind: $kind, role: $role)
  }

  var body: some View {
    let items = pages.items.filter { kind.isEmpty || $0.libraryKind == kind }
    let roles = actress == nil ? person.availableRoles(in: items) : []
    let selectedRole = roles.count > 1 && roles.contains(role) ? role : ""
    ScrollView {
      VStack(alignment: .leading, spacing: 24) {
        HStack(spacing: 16) {
          PersonAvatar(
            client: store.client, person: person,
            portrait: actress.map { .identity($0.id) } ?? favoritePortrait, size: 80)
          VStack(alignment: .leading, spacing: 8) {
            Text(person.name).font(.title2.bold()).lineLimit(2)
            if person.kind == "person" {
              let liked = store.data.favorites.contains(where: person.matchesIdentity)
              Button(liked ? "取消收藏" : "收藏演职员", systemImage: liked ? "heart.fill" : "heart") {
                Task { await store.change(liked ? "unfavorite" : "favorite", favorite: person) }
              }.buttonStyle(MediaButtonStyle())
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
          }.buttonStyle(MediaCardButtonStyle())
        }
        HStack {
          MediaHeading(person.kind == "person" ? "参与作品" : "登场作品")
          Spacer()
          if person.kind == "person" && roles.count > 1 {
            Picker("职务", selection: Binding(get: { selectedRole }, set: { role = $0 })) {
              Text("全部职务").tag("")
              ForEach(roles, id: \.self) { key in
                Text(Favorite.labels[key] ?? key).tag(key)
              }
            }.labelsHidden().fixedSize()
          }
          Button("筛选作品", systemImage: "slider.horizontal.3") { filtering.toggle() }
            .buttonStyle(MediaButtonStyle(.icon)).popover(isPresented: $filtering) {
              filterForm
            }
        }
        if !pages.items.isEmpty || (!loading && !failed) {
          CreditRows(
            client: store.client, person: person, role: selectedRole,
            items: items, loading: loading, actress: actress, compact: compact)
        }
        if failed {
          MediaRetry("重新加载") { retry += 1 }
        } else if loading {
          MediaLoading().frame(maxWidth: .infinity)
        }
      }.padding(compact ? 16 : 24).frame(maxWidth: .infinity, alignment: .leading)
    }.onChange(of: kind) { role = "" }.mediaPage().navigationTitle(person.displayName)
      .mediaPanelTheme()
      .task(id: [
        String(retry), year, minRating, person.displayName, actress?.libraryID ?? "",
        actress?.id.uuidString ?? "",
      ]) {
        let filters = [
          year, minRating, person.displayName, actress?.libraryID ?? "",
          actress?.id.uuidString ?? "",
        ]
        if loadedFilters != filters {
          role = ""
          pages = CatalogPages()
          loadedFilters = filters
        } else if !failed && !loading && pages.next.isEmpty {
          return
        }
        loading = true
        failed = false
        var rules = CatalogRules()
        rules["year"] = year
        rules["minRating"] = minRating
        guard rules.valid else {
          loading = false
          failed = true
          return
        }
        var request =
          actress?.request(rules)
          ?? CatalogQuery(
            library: "", search: person.name, filter: "", allLibraries: true, group: person.kind,
            rules: rules, globalCriteria: true
          ).request(after: "")
        do {
          repeat {
            try Task.checkCancellation()
            let cursor = pages.next
            request.after = cursor
            let page: Mymedia_V1_CatalogResponse
            if let fetchPage {
              page = try await fetchPage(request)
            } else {
              page = try await CatalogClient(store.client.address).fetch(
                request
              )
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
  var actress: ActressCredit?
  var compact = false

  nonisolated static func groups(_ items: [Clip]) -> [[Clip]] {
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

  var matches: [Clip] {
    items.filter { item in
      if let actress {
        return item.libraryID == actress.libraryID
          && item.actressCredits.contains { $0.id == actress.id }
      }
      let roles = person.credits(item)
      return role.isEmpty ? !roles.isEmpty : roles.contains(role)
    }
  }

  var body: some View {
    let matches = self.matches
    if matches.isEmpty && !loading {
      MediaEmptyState("暂无匹配作品", systemImage: "film").frame(maxWidth: .infinity)
    }
    LazyVGrid(
      columns: PosterLayout.favoriteColumns(compact: compact, spacing: 16, minimumWidth: 145),
      spacing: compact ? 16 : 22
    ) {
      ForEach(Self.groups(matches), id: \.first?.id) { group in
        if let item = group.first { tile(item, group: group) }
      }
    }
  }

  private func tile(_ item: Clip, group: [Clip]) -> some View {
    let labels =
      actress != nil
      ? ["女优"]
      : Set(group.flatMap { person.credits($0) }.compactMap { Favorite.labels[$0] })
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
          Text(item.series.isEmpty ? item.title : item.series)
            .font(compact ? .subheadline.weight(.semibold) : .headline).lineLimit(2)
          Text(
            ([String(item.detail("date").prefix(4)), item.detail("rating")] + labels)
              .filter { !$0.isEmpty }.joined(separator: " · ")
          ).font(compact ? .caption : .subheadline).foregroundStyle(.secondary)
        }
      }.buttonStyle(MediaCardButtonStyle())
      ForEach(others, id: \.self) { other in
        NavigationLink {
          CreditProfile(store: ShelfStore.shared(client), person: other)
        } label: {
          Text((other.kind == "character" ? "饰演 · " : "饰演者 · ") + other.displayName)
            .font(.subheadline)
        }.buttonStyle(MediaCardButtonStyle()).foregroundStyle(.tint)
      }
    }
  }
}
