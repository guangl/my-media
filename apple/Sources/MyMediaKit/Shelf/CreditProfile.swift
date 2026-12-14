import SwiftUI

extension Favorite {
  static let roles = ["actors", "directors", "voices", "characters"]
  static let labels = ["actors": "演员", "directors": "导演", "voices": "声优", "characters": "角色"]
  static func names(_ item: Clip, _ field: String) -> [String] {
    item.detail(field).components(separatedBy: CharacterSet(charactersIn: "、,，;；/\n"))
      .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
  }

  func credits(_ item: Clip) -> [String] {
    Self.roles.filter { field in
      (field == "characters") == (kind == "character")
        && Self.names(item, field).contains { $0.caseInsensitiveCompare(name) == .orderedSame }
    }
  }
}

struct CreditProfile: View {
  let store: ShelfStore
  let person: Favorite
  @State private var pages = CatalogPages()
  @State private var role = ""
  @State private var retry = 0
  @State private var failed = false
  @State private var loading = true
  var body: some View {
    List {
      let liked = store.data.favorites.contains(person)
      Button(liked ? "取消收藏" : "收藏", systemImage: liked ? "heart.fill" : "heart") {
        Task { await store.change(liked ? "unfavorite" : "favorite", favorite: person) }
      }
      if person.kind == "person" {
        Picker("职务", selection: $role) {
          Text("全部").tag("")
          ForEach(Favorite.roles.dropLast(), id: \.self) { key in
            Text(Favorite.labels[key] ?? key).tag(key)
          }
        }
      }
      Section(person.kind == "person" ? "已收录的参与作品" : "已收录的登场记录") {
        if failed {
          Button("重新加载") { retry += 1 }
        } else if loading {
          ProgressView()
        } else {
          CreditRows(client: store.client, person: person, role: role, items: pages.items)
          HStack {
            Button("上一页") { pages.move(back: true) }.disabled(pages.number == 1)
            Spacer()
            Text("第 \(pages.number) 页")
            Spacer()
            Button("下一页") { pages.move(back: false) }.disabled(pages.next.isEmpty)
          }.buttonStyle(.borderless)
        }
      }
    }.navigationTitle(person.name)
      .task(id: [pages.number, retry]) {
        loading = true
        failed = false
        let query = CatalogQuery(
          library: "", search: person.name, filter: "", allLibraries: true, group: person.kind)
        do {
          let page = try await StatusClient.client(store.client.address).catalog(
            request: query.request(after: pages.cursor)
          ).result.get()
          try Task.checkCancellation()
          pages.receive(page)
        } catch {
          if Task.isCancelled { return }
          failed = true
        }
        loading = false
      }
  }
}

struct CreditRows: View {
  let client: PlaybackClient
  let person: Favorite
  let role: String
  let items: [Clip]
  var body: some View {
    let matches = items.filter { item in
      let roles = person.credits(item)
      return role.isEmpty ? !roles.isEmpty : roles.contains(role)
    }
    if matches.isEmpty { Text("本页没有符合条件的记录") }
    ForEach(matches, id: \.id) { item in
      NavigationLink {
        ClipDetail(client: client, library: item.libraryID, clip: item)
      } label: {
        VStack(alignment: .leading) {
          Text(item.title)
          Text(
            ([item.libraryName, item.season, item.episode]
              + person.credits(item).compactMap { Favorite.labels[$0] }).filter { !$0.isEmpty }
              .joined(separator: " · ")
          ).font(.caption)
        }
      }
    }
  }
}
