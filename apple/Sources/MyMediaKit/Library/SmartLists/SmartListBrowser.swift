import MyMediaUI
import SwiftUI

struct SmartListRows: View {
  @Binding var lists: LibraryLists
  let edit: (SmartList) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var deleting: SmartList?
  @State private var stale = false

  var body: some View {
    Section("智能列表") {
      ForEach(lists.saved.keys.sorted(), id: \.self) { name in
        if let rules = lists.saved[name] {
          let entry = SmartList(id: name, rules: rules)
          HStack(spacing: 4) {
            Button(name) { if lists.select(name) { dismiss() } }
              .lineLimit(2).multilineTextAlignment(.leading)
            Spacer()
            Button {
              edit(entry)
            } label: {
              Image(systemName: "pencil").frame(width: MediaMetrics.height)
            }.accessibilityLabel("编辑“\(name)”").help("编辑名称和筛选条件")
            Button(role: .destructive) {
              deleting = entry
            } label: {
              Image(systemName: "trash").frame(width: MediaMetrics.height)
            }.accessibilityLabel("删除“\(name)”").help("删除智能列表")
          }.buttonStyle(MediaButtonStyle(.inline))
        }
      }
      if stale { MediaNotice("列表已在其他窗口更改或删除，请重新选择。", .warning) }
    }
    .confirmationDialog(
      "删除智能列表“\(deleting?.id ?? "")”？",
      isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
      titleVisibility: .visible, presenting: deleting
    ) { list in
      Button("删除智能列表", role: .destructive) { stale = !lists.remove(list) }
      Button("取消", role: .cancel) {}
    } message: { _ in
      Text("保留影片和当前筛选条件。")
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
