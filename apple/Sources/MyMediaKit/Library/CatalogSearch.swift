import Foundation
import SwiftUI

struct RecentSearches {
  private let key: String
  private let storage: UserDefaults

  init(address: String, storage: UserDefaults = .standard) {
    key = "MyMedia.search." + address
    self.storage = storage
  }

  var values: [String] { storage.stringArray(forKey: key) ?? [] }

  @discardableResult func remember(_ input: String) -> [String] {
    let term = input.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !term.isEmpty, term.count <= 96 else { return values }
    var recent = values.filter { $0.lowercased() != term.lowercased() }
    recent.insert(term, at: 0)
    let terms = Array(recent.prefix(20))
    storage.set(terms, forKey: key)
    return terms
  }

  @discardableResult func clear() -> [String] {
    storage.removeObject(forKey: key)
    return []
  }
}

struct SearchSuggestions: View {
  let terms: [String]
  let clear: () -> Void

  var body: some View {
    ForEach(terms, id: \.self) { term in
      Label(term, systemImage: "clock").searchCompletion(term)
    }
    Button("清空搜索历史", action: clear)
  }
}

struct CatalogSearch: View {
  let client: PlaybackClient
  let selected: Mymedia_V1_Library
  let libraries: [Mymedia_V1_Library]
  @Binding var library: String
  let search: String
  @State private var lists = LibraryLists()
  @State private var searchFilters = LibraryLists()
  @State private var globalState = ""
  @State private var editing = false
  @State private var refresh = UUID()
  private var storageKey: String { LibraryLists.key(client.address, library) }
  @State var global = true
  #if os(iOS)
    @State private var group = "work"
  #else
    @State private var group = ""
  #endif
  #if os(iOS)
    var phoneSearch = true
  #else
    var phoneSearch = false
  #endif

  private var librarySelector: some View {
    ScrollViewReader { proxy in
      ScrollView(.horizontal) {
        HStack(spacing: 8) {
          ForEach(libraries, id: \.id) { lib in
            let selected = lib.id == library
            Button {
              library = lib.id
            } label: {
              Text(lib.name).font(.body.weight(selected ? .semibold : .regular))
                .lineLimit(1).fixedSize().padding(.horizontal, 16).padding(.vertical, 8)
                .foregroundStyle(selected ? Color.black : Color.primary)
                .background(selected ? Color.white : Color.primary.opacity(0.08), in: Capsule())
                .overlay(Capsule().stroke(.secondary.opacity(0.24)))
                .frame(minHeight: 44).contentShape(Rectangle())
            }.buttonStyle(.plain).id(lib.id).accessibilityAddTraits(selected ? .isSelected : [])
          }
        }
      }.scrollIndicators(.hidden).onChange(of: library, initial: true) {
        proxy.scrollTo(library, anchor: .center)
      }
    }
  }

  var body: some View {
    let term = search.trimmingCharacters(in: .whitespacesAndNewlines)
    let all = global && !term.isEmpty
    let filter = all ? $globalState : $lists.current.state
    let filteringSearch = phoneSearch && !term.isEmpty
    let query: CatalogQuery =
      if term.isEmpty {
        if phoneSearch {
          CatalogQuery.libraryWall(library, kind: selected.kind, rules: lists.current)
        } else {
          CatalogQuery.desktopLibrary(library, kind: selected.kind, rules: lists.current)
        }
      } else {
        CatalogQuery(
          library: library, search: term, filter: filteringSearch ? "" : filter.wrappedValue,
          allLibraries: all, group: group,
          rules: filteringSearch ? searchFilters.current : (all ? CatalogRules() : lists.current),
          globalCriteria: filteringSearch && all)
      }
    if !term.isEmpty || phoneSearch {
      HStack {
        if !term.isEmpty {
          Picker("搜索范围", selection: $global) {
            Text("全部媒体库").tag(true)
            Text("当前库").tag(false)
          }
        }
        if !all && !term.isEmpty {
          Picker("媒体库", selection: $library) {
            ForEach(libraries, id: \.id) { lib in Text(lib.name).tag(lib.id) }
          }
        } else if term.isEmpty {
          librarySelector
        }
        Spacer()
        if filteringSearch {
          Button(
            "筛选搜索结果",
            systemImage: searchFilters.current.values.isEmpty
              ? "line.3.horizontal.decrease.circle" : "line.3.horizontal.decrease.circle.fill"
          ) {
            editing = true
          }.labelStyle(.iconOnly)
        } else if !all {
          #if os(macOS)
            if lists.current != CatalogRules() {
              CatalogSelection(rules: $lists.current, sortedByGroup: !query.group.isEmpty) {
                refresh = UUID()
              }
            }
          #endif
          Button(
            "筛选与排序",
            systemImage: lists.current == CatalogRules()
              ? "line.3.horizontal.decrease.circle" : "line.3.horizontal.decrease.circle.fill"
          ) {
            editing = true
          }.labelStyle(.iconOnly)
        }
        if !phoneSearch {
          Picker("状态", selection: filter) {
            Text("全部状态").tag("")
            if all || ["music", "novel", "comic"].contains(selected.kind) {
              Text("已索引").tag("indexed")
            }
            if all || !["music", "novel", "comic"].contains(selected.kind) {
              Text("已匹配").tag("ready")
              Text("待核对").tag("review")
            }
            Text("暂不可用").tag("offline")
            Text("缺失").tag("missing")
            Text("异常").tag("error")
          }
        }
      }.pickerStyle(.menu).labelsHidden().padding(.horizontal)
    }
    if !term.isEmpty {
      Picker("结果分类", selection: $group) {
        if !phoneSearch { Text("全部").tag("") }
        Text("作品").tag("work")
        Text("演职员").tag("person")
        Text("角色").tag("character")
        Text("分集").tag("episode")
      }.pickerStyle(.segmented).padding(.horizontal)
    }
    Group {
      CatalogBrowser(
        client: client, kind: selected.kind, query: query,
        smartList: term.isEmpty && !editing
          && lists.saved.values.contains(lists.current),
        phoneRules: !phoneSearch && term.isEmpty ? $lists.current : nil,
        editFilters: { editing = true }, phoneSearch: phoneSearch
      )
      .id(query).id(refresh)
    }
    .onChange(of: storageKey, initial: true) { lists = LibraryLists.read(storageKey) }
    .onChange(of: lists) { lists.write(storageKey) }
    .sheet(
      isPresented: $editing,
      content: {
        CatalogFilters(lists: filteringSearch ? $searchFilters : $lists, searching: filteringSearch)
      })
  }
}

extension Mymedia_V1_CatalogItem {
  func matchDetails(_ group: String) -> String {
    let labels = ["actors": "演员", "directors": "导演", "voices": "声优", "characters": "角色"]
    let keys =
      group == "person"
      ? ["actors", "directors", "voices"] : group == "character" ? ["characters"] : []
    return fields.compactMap { field -> String? in
      guard keys.contains(field.key), let label = labels[field.key], !field.value.isEmpty else {
        return nil
      }
      return label + " · " + field.value
    }.joined(separator: "　")
  }
}

struct LibraryTiles: View {
  let client: PlaybackClient
  let libraries: [Mymedia_V1_Library]
  let counts: LibraryCounts?
  @Environment(\.dynamicTypeSize) private var type

  #if os(macOS)
    private let minimum: CGFloat = 260
    private let height: CGFloat = 108
    private let iconSize: CGFloat = 54
    private let titleFont = Font.title3.bold()
    private let countFont = Font.subheadline
    private let gap: CGFloat = 16
  #else
    private var minimum: CGFloat { type.isAccessibilitySize ? 240 : 144 }
    private let height: CGFloat = 86
    private let iconSize: CGFloat = 58
    private let titleFont = Font.headline
    private let countFont = Font.footnote
    private let gap: CGFloat = 12
  #endif

  var body: some View {
    LazyVGrid(
      columns: [GridItem(.adaptive(minimum: minimum), spacing: gap)],
      spacing: gap
    ) {
      ForEach(libraries, id: \.id) { library in
        NavigationLink {
          #if os(iOS)
            PhoneCatalogSection(client: client, source: library, count: nil, expanded: true)
              .background { Wallpaper() }
              .navigationBarTitleDisplayMode(.inline)
          #else
            CatalogSearch(
              client: client, selected: library, libraries: [library],
              library: .constant(library.id), search: ""
            )
            .navigationTitle(library.name)
          #endif
        } label: {
          tile(library)
        }.buttonStyle(.plain)
      }
    }
  }

  private func artwork(_ library: Mymedia_V1_Library) -> (String, Color) {
    switch library.kind {
    case "anime": ("sparkles.tv.fill", Color(red: 0.42, green: 0.38, blue: 0.78))
    case "series": ("tv.fill", .blue)
    case "movie" where library.name.contains("剧场") || library.name.contains("动画"):
      ("theatermasks.fill", Color(red: 0.76, green: 0.37, blue: 0.27))
    case "movie": ("film.fill", .teal)
    case "documentary": ("globe.asia.australia.fill", .green)
    case "music": ("music.note", .pink)
    case "novel", "comic": ("book.fill", .indigo)
    default: ("play.rectangle.fill", .cyan)
    }
  }

  private func tile(_ library: Mymedia_V1_Library) -> some View {
    let (icon, color) = artwork(library)
    let caption = counts?.libraries.first { $0.id == library.id }?.caption
    return VStack(alignment: .leading, spacing: 5) {
      Text(library.name).font(titleFont).lineLimit(1)
      Text(library.unavailable.isEmpty ? caption ?? "" : "部分路径离线")
        .font(countFont).foregroundStyle(.white.opacity(0.85)).lineLimit(1, reservesSpace: true)
    }
    .foregroundStyle(.white)
    .padding(.leading, height * 0.17).padding(.trailing, iconSize + 16)
    .frame(maxWidth: .infinity, minHeight: height, alignment: .leading)
    .background {
      ZStack(alignment: .trailing) {
        LinearGradient(
          colors: [color.opacity(0.30), color.opacity(0.72)], startPoint: .bottomLeading,
          endPoint: .topTrailing
        )
        .background(Color.black)
        Image(systemName: icon).font(.system(size: iconSize, weight: .medium))
          .foregroundStyle(.white.opacity(0.32)).padding(.trailing, 14)
        AsyncImage(
          url: URL(string: client.address)?.appending(path: "manage/cover/" + library.id)
        ) { phase in
          if let image = phase.image {
            image.resizable().scaledToFill().overlay(.black.opacity(0.55))
          }
        }
      }.accessibilityHidden(true)
    }
    .clipShape(.rect(cornerRadius: 16))
    .accessibilityElement(children: .combine)
  }
}

#if os(iOS)
  struct PhoneCatalog: View {
    let client: PlaybackClient
    let libraries: [Mymedia_V1_Library]
    let counts: LibraryCounts?
    @Binding var library: String
    @Binding var showingAll: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
      VStack(spacing: 0) {
        if libraries.count > 1 {
          ScrollView(.horizontal) {
            HStack(spacing: 4) {
              category("全部", selected: showingAll) { showingAll = true }
              ForEach(libraries, id: \.id) { source in
                category(
                  source.name, selected: !showingAll && library == source.id
                ) {
                  showingAll = false
                  library = source.id
                }
              }
            }.padding(.horizontal, Cinema.inset)
          }.scrollIndicators(.hidden)
        }
        // The global catalog RPC requires a search term. Keep each library's
        // ordering and pagination independent when browsing without a query.
        let grouped = showingAll && libraries.count > 1
        VStack(spacing: 18) {
          ForEach(libraries.filter { grouped || $0.id == library }, id: \.id) { source in
            PhoneCatalogSection(
              client: client, source: source,
              count: counts?.libraries.first { $0.id == source.id }?.caption)
          }
        }.id(grouped ? "" : library)
      }
    }

    private func category(_ name: String, selected: Bool, action: @escaping () -> Void) -> some View
    {
      Button(action: action) {
        Text(name).font(.subheadline.bold()).lineLimit(1)
          .padding(.horizontal, 12).padding(.vertical, 10)
          .foregroundStyle(selected ? (scheme == .dark ? Color.black : .white) : .primary)
          .background(selected ? Cinema.tint(scheme) : Color.clear, in: Capsule())
          .frame(minHeight: 44).contentShape(Rectangle())
      }.buttonStyle(.plain).accessibilityAddTraits(selected ? .isSelected : [])
    }
  }

  private struct PhoneCatalogSection: View {
    let client: PlaybackClient
    let source: Mymedia_V1_Library
    let count: String?
    let expanded: Bool
    @State private var lists: LibraryLists
    @State private var editing = false

    init(client: PlaybackClient, source: Mymedia_V1_Library, count: String?, expanded: Bool = false)
    {
      self.expanded = expanded
      self.client = client
      self.source = source
      self.count = count
      _lists = State(
        initialValue: LibraryLists.read(LibraryLists.key(client.address, source.id)))
    }

    var body: some View {
      let query = CatalogQuery.libraryWall(source.id, kind: source.kind, rules: lists.current)
      CatalogBrowser(
        client: client, kind: source.kind, query: query,
        smartList: !editing && lists.saved.values.contains(lists.current),
        phoneRules: $lists.current, editFilters: { editing = true },
        sectionName: source.name, sectionCount: count, expanded: expanded
      ).id(query)
        .sheet(isPresented: $editing) { CatalogFilters(lists: $lists) }
        .onChange(of: lists) { lists.write(LibraryLists.key(client.address, source.id)) }
    }
  }
#endif
