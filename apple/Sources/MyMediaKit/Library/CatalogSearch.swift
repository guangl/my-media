import Foundation
import MyMediaAPI
import MyMediaUI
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

extension CatalogQuery {
  static func filteredWorkSearch(_ term: String, library: String?, rules: CatalogRules) -> Self {
    var query = workSearch(term, library: library)
    // Search is ranked by the service. A library wall's sort or state must never accompany it.
    query.rules.values = rules.values
    query.globalCriteria = query.allLibraries && !rules.values.isEmpty
    return query
  }
}

struct CatalogSearch: View {
  let client: PlaybackClient
  let selected: Mymedia_V1_Library
  let libraries: [Mymedia_V1_Library]
  @Binding var library: String
  let search: String
  var allLibraries = false
  @State private var searchLists = LibraryLists()
  @State private var editing = false
  private var storageKey: String { LibraryLists.key(client.address, library) }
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
              MediaChoice(title: lib.name, selected: selected)
            }.buttonStyle(MediaCardButtonStyle()).id(lib.id).accessibilityAddTraits(
              selected ? .isSelected : [])
          }
        }
      }.scrollIndicators(.hidden).onChange(of: library, initial: true) {
        proxy.scrollTo(library, anchor: .center)
      }
    }
  }

  private func searchControls(browsing: Bool) -> some View {
    let filters = searchLists.current
    return HStack(spacing: 10) {
      if browsing {
        librarySelector
      } else {
        Text(allLibraries ? "全部媒体库" : selected.name)
          .lineLimit(1).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
      }
      if !filters.values.isEmpty {
        Button("清除 \(filters.values.count) 项筛选") { searchLists.current = CatalogRules() }
          .buttonStyle(MediaButtonStyle(.inline))
          .accessibilityHint(filters.smartListSummary)
      }
      Button(
        "筛选搜索结果",
        systemImage: filters.values.isEmpty
          ? "line.3.horizontal.decrease.circle" : "line.3.horizontal.decrease.circle.fill"
      ) { editing = true }.buttonStyle(MediaButtonStyle(.icon))
    }.padding(.horizontal)
  }

  var body: some View {
    if phoneSearch {
      // Browsing the search tab must not edit the library's saved filters.
      browser(lists: $searchLists)
        .onChange(of: storageKey) { searchLists = LibraryLists() }
    } else {
      StoredLibraryLists(storageKey) { lists in
        browser(lists: lists)
      }.id(storageKey)
    }
  }

  @ViewBuilder private func browser(lists binding: Binding<LibraryLists>) -> some View {
    let lists = binding.wrappedValue
    let term = search.trimmingCharacters(in: .whitespacesAndNewlines)
    let query: CatalogQuery =
      if term.isEmpty {
        if phoneSearch {
          CatalogQuery.libraryWall(library, kind: selected.kind, rules: lists.current)
        } else {
          CatalogQuery.desktopLibrary(library, kind: selected.kind, rules: lists.current)
        }
      } else if phoneSearch {
        CatalogQuery.filteredWorkSearch(
          term, library: allLibraries ? nil : library, rules: lists.current)
      } else {
        CatalogQuery.workSearch(term, library: allLibraries ? nil : library)
      }
    if phoneSearch { searchControls(browsing: term.isEmpty) }
    Group {
      CatalogBrowser(
        client: client, kind: selected.kind, query: query,
        smartList: term.isEmpty && !editing
          && lists.saved.values.contains(lists.current),
        phoneRules: !phoneSearch && term.isEmpty ? binding.current : nil,
        editFilters: { editing = true }, sectionName: "搜索", expanded: phoneSearch,
        phoneSearch: phoneSearch || !term.isEmpty
      )
      .id(query)
    }
    .mediaSheet(isPresented: $editing) { CatalogFilters(lists: binding, searching: phoneSearch) }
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
            .mediaDestination().navigationTitle(library.name)
          #endif
        } label: {
          tile(library)
        }.buttonStyle(MediaCardButtonStyle())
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
        MediaArtwork(
          url: URL(string: client.address)?.appending(path: "manage/cover/" + library.id),
          pixels: 720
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
        MediaChoice(title: name, selected: selected)
      }.buttonStyle(MediaCardButtonStyle()).accessibilityAddTraits(selected ? .isSelected : [])
    }
  }

  private struct PhoneCatalogSection: View {
    let client: PlaybackClient
    let source: Mymedia_V1_Library
    let count: String?
    let expanded: Bool
    @State private var editing = false

    init(client: PlaybackClient, source: Mymedia_V1_Library, count: String?, expanded: Bool = false)
    {
      self.expanded = expanded
      self.client = client
      self.source = source
      self.count = count
    }

    var body: some View {
      StoredLibraryLists(LibraryLists.key(client.address, source.id)) { $lists in
        let query = CatalogQuery.libraryWall(source.id, kind: source.kind, rules: lists.current)
        CatalogBrowser(
          client: client, kind: source.kind, query: query,
          smartList: !editing && lists.saved.values.contains(lists.current),
          phoneRules: $lists.current, editFilters: { editing = true },
          sectionName: source.name, sectionCount: count, expanded: expanded
        ).id(query)
          .mediaSheet(isPresented: $editing) { CatalogFilters(lists: $lists) }
      }
    }
  }
#endif
