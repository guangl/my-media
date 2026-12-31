import MyMediaUI
import SwiftUI

struct SmartListRow: View {
  let title: String
  let rules: CatalogRules
  @Binding var lists: LibraryLists
  let edit: () -> Void
  let finish: () -> Void
  @State private var renaming = false
  @State private var name = ""
  @State private var deleting = false

  var body: some View {
    if renaming {
      nameEditor
    } else {
      HStack(spacing: 12) {
        Button {
          if lists.select(title) { finish() }
        } label: {
          VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.headline).lineLimit(2)
            Text(rules.smartListSummary).font(.caption).foregroundStyle(.secondary).lineLimit(2)
          }
          .multilineTextAlignment(.leading)
          .frame(maxWidth: .infinity, alignment: .leading)
          .contentShape(Rectangle())
        }
        .buttonStyle(MediaCardButtonStyle())
        .accessibilityHint("应用已保存的筛选条件")
        actions
      }
      .confirmationDialog(
        "删除智能列表“\(title)”？", isPresented: $deleting, titleVisibility: .visible
      ) {
        Button("删除智能列表", role: .destructive) { lists.saved.removeValue(forKey: title) }
        Button("取消", role: .cancel) {}
      } message: {
        Text("只删除保存的条件，保留媒体库中的作品和当前筛选。")
      }
    }
  }

  private var actions: some View {
    Menu {
      Button("编辑筛选条件", systemImage: "slider.horizontal.3", action: edit)
      Button("重命名", systemImage: "pencil") {
        name = title
        renaming = true
      }
      Divider()
      Button("删除智能列表", systemImage: "trash", role: .destructive) { deleting = true }
    } label: {
      Label("管理智能列表“\(title)”", systemImage: "ellipsis.circle").labelStyle(.iconOnly)
    }
    .menuIndicator(.hidden)
    .fixedSize()
    .help("管理智能列表“\(title)”")
  }

  private var nameEditor: some View {
    let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
    let duplicate = lists.saved[trimmed] != nil
    return VStack(alignment: .leading, spacing: 8) {
      TextField("智能列表名称", text: $name).mediaField()
      if duplicate && trimmed != title {
        MediaNotice("名称已存在，请换一个名称。", .warning)
      }
      HStack {
        Spacer()
        Button("取消") { renaming = false }
        Button("确定") {
          if lists.rename(title, to: name) { renaming = false }
        }.disabled(trimmed.isEmpty || duplicate || trimmed.contains("\0"))
      }.buttonStyle(MediaButtonStyle(.inline))
    }
  }
}
