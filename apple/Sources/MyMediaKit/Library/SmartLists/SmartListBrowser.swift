import MyMediaUI
import SwiftUI

struct SmartListRows: View {
  @Binding var lists: LibraryLists
  let edit: (SmartList) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var stale = false

  var body: some View {
    Section("智能列表") {
      ForEach(lists.saved.keys.sorted(), id: \.self) { name in
        if let rules = lists.saved[name] {
          let entry = SmartList(id: name, rules: rules)
          SmartListRow(
            title: name, rules: rules, lists: $lists, edit: { edit(entry) },
            finish: { dismiss() }, stale: $stale)
        }
      }
      if stale { MediaNotice("列表已在其他窗口更改或删除，请重新选择。", .warning) }
    }
  }
}

struct SmartListBrowser: View {
  let client: PlaybackClient
  let library: String
  let kind: String
  let name: String
  let saved: (String) -> Void
  @State private var editing: SmartList?

  var body: some View {
    StoredLibraryLists(LibraryLists.key(client.address, library)) { $lists in
      Group {
        if let rules = lists.saved[name] {
          CatalogBrowser(
            client: client, kind: kind,
            query: CatalogQuery.desktopLibrary(library, kind: kind, rules: rules),
            smartList: editing == nil
          ).id(rules).mediaPage().navigationTitle(name)
            .toolbar {
              Button("编辑智能列表", systemImage: "pencil") {
                editing = SmartList(id: name, rules: rules)
              }.help("编辑智能列表")
            }
        } else {
          MediaEmptyState("智能列表已移除", systemImage: "line.3.horizontal.decrease")
        }
      }.mediaSheet(item: $editing) { original in
        CatalogFilters(lists: $lists, editing: original, sidebarSaved: saved)
      }
    }
  }
}
