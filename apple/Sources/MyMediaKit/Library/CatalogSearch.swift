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
  @State private var globalState = ""
  @State private var editing = false
  @State private var refresh = UUID()
  private var storageKey: String { LibraryLists.key(client.address, library) }
  @State var global = true
  @State private var group = ""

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
    let query = CatalogQuery(
      library: library, search: term, filter: filter.wrappedValue,
      allLibraries: all, group: term.isEmpty ? "" : group,
      rules: all ? CatalogRules() : lists.current)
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
      if !all {
        #if os(macOS)
          if lists.current != CatalogRules() {
            CatalogSelection(rules: $lists.current, sortedByGroup: !query.group.isEmpty) {
              refresh = UUID()
            }
          }
        #endif
        Button(
          "筛选与智能列表",
          systemImage: lists.current == CatalogRules()
            ? "line.3.horizontal.decrease.circle" : "line.3.horizontal.decrease.circle.fill"
        ) {
          editing = true
        }.labelStyle(.iconOnly)
      }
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
    }.pickerStyle(.menu).labelsHidden().padding(.horizontal)
      .onChange(of: storageKey, initial: true) { lists = LibraryLists.read(storageKey) }
      .onChange(of: lists) { lists.write(storageKey) }
      .sheet(
        isPresented: $editing,
        content: { CatalogFilters(lists: $lists) })
    if !term.isEmpty {
      Picker("结果分类", selection: $group) {
        Text("全部").tag("")
        Text("作品").tag("work")
        Text("人物").tag("person")
        Text("角色").tag("character")
        Text("分集").tag("episode")
      }.pickerStyle(.segmented).padding(.horizontal)
    }
    CatalogBrowser(
      client: client, kind: selected.kind, query: query,
      smartList: term.isEmpty && !editing
        && lists.saved.values.contains(lists.current)
    )
    .id(query).id(refresh)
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

#if os(iOS)
  struct LibraryTiles: View {
    let client: PlaybackClient
    let libraries: [Mymedia_V1_Library]
    let counts: LibraryCounts?
    let select: (String) -> Void
    @Environment(\.dynamicTypeSize) private var type

    var body: some View {
      LazyVGrid(
        columns: [GridItem(.adaptive(minimum: type.isAccessibilitySize ? 240 : 144), spacing: 12)],
        spacing: 12
      ) {
        ForEach(libraries, id: \.id) { library in
          Button {
            select(library.id)
          } label: {
            tile(library)
          }.buttonStyle(.plain)
        }
      }
    }

    private func artwork(_ library: Mymedia_V1_Library) -> (String, Color) {
      switch library.kind {
      case "anime": ("sparkles.tv.fill", .purple)
      case "series": ("tv.fill", .blue)
      case "movie" where library.name.contains("剧场"): ("theatermasks.fill", .orange)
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
        Text(library.name).font(.headline).lineLimit(1)
        Text(library.unavailable.isEmpty ? caption ?? "" : "部分路径离线")
          .font(.footnote).foregroundStyle(.white.opacity(0.8)).lineLimit(1, reservesSpace: true)
      }
      .foregroundStyle(.white)
      .padding(.leading, 15).padding(.trailing, 38)
      .frame(maxWidth: .infinity, minHeight: 86, alignment: .leading)
      .background {
        ZStack(alignment: .trailing) {
          LinearGradient(
            colors: [color.opacity(0.30), color.opacity(0.72)], startPoint: .bottomLeading,
            endPoint: .topTrailing
          )
          .background(Color.black)
          Image(systemName: icon).font(.system(size: 58, weight: .medium))
            .rotationEffect(.degrees(-12)).offset(x: 8, y: 9).foregroundStyle(.white.opacity(0.25))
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

  struct PhoneCatalog: View {
    let client: PlaybackClient
    let libraries: [Mymedia_V1_Library]
    let counts: LibraryCounts?
    @Binding var library: String
    @Binding var showingAll: Bool
    @Environment(\.cinemaStyle) private var style
    @Environment(\.themeStore) private var theme
    @Environment(\.colorScheme) private var scheme

    var body: some View {
      VStack(spacing: 0) {
        if !showingAll && libraries.count > 1 {
          ScrollView(.horizontal) {
            HStack(spacing: 4) {
              category("全部", selected: false) { showingAll = true }
              ForEach(libraries, id: \.id) { source in
                category(
                  source.name, selected: library == source.id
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
        ScrollView {
          LazyVStack(spacing: 18) {
            if grouped {
              LibraryTiles(client: client, libraries: libraries, counts: counts) { id in
                library = id
                showingAll = false
              }.padding(.horizontal, Cinema.inset).padding(.top, 8)
            }
            ForEach(libraries.filter { grouped || $0.id == library }, id: \.id) { source in
              PhoneCatalogSection(client: client, source: source, grouped: grouped)
            }
          }
        }.id(grouped ? "" : library)
      }
      .background { Wallpaper() }
      .toolbar {
        if let theme {
          Button {
            theme.setCatalogLayout(style.layout == "网格" ? "列表" : "网格")
          } label: {
            Label(
              style.layout == "网格" ? "列表" : "网格",
              systemImage: style.layout == "网格" ? "list.bullet" : "square.grid.3x3")
          }
        }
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
    let grouped: Bool
    @State private var lists: LibraryLists
    @State private var editing = false

    init(client: PlaybackClient, source: Mymedia_V1_Library, grouped: Bool) {
      self.client = client
      self.source = source
      self.grouped = grouped
      _lists = State(
        initialValue: LibraryLists.read(
          LibraryLists.key(client.address, source.id), defaultOrder: "added_desc"))
    }

    var body: some View {
      let rules = lists.current
      let query = CatalogQuery(library: source.id, search: "", filter: rules.state, rules: rules)
      VStack(spacing: 0) {
        if grouped {
          Text(source.name).font(.headline)
            .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Cinema.inset)
        }
        CatalogBrowser(
          client: client, kind: source.kind, query: query,
          smartList: !editing && lists.saved.values.contains(rules),
          phoneRules: $lists.current, editFilters: { editing = true }
        ).id(query)
      }
      .sheet(isPresented: $editing) { CatalogFilters(lists: $lists) }
      .onChange(of: lists) { lists.write(LibraryLists.key(client.address, source.id)) }
    }
  }
#endif
