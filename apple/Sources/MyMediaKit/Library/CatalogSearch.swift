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

  func remember(_ input: String) {
    let term = input.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !term.isEmpty, term.count <= 96 else { return }
    var recent = values.filter { $0.lowercased() != term.lowercased() }
    recent.insert(term, at: 0)
    storage.set(Array(recent.prefix(20)), forKey: key)
  }

  func clear() { storage.removeObject(forKey: key) }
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
  @State private var global = true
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
