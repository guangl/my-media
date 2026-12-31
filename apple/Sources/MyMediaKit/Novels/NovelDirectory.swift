import MyMediaAPI
import MyMediaUI
import SwiftUI

struct NovelDirectory: View {
  let units: [Mymedia_V1_ContentUnit]
  let current: Int
  let select: (Int) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var query = ""
  @State private var matches: [Int] = []
  @State private var searching = true

  var body: some View {
    NavigationStack {
      VStack(spacing: 0) {
        MediaSearchField("搜索章节、卷名或序号", text: $query, loading: searching)
          .padding()
        ScrollViewReader { proxy in
          List(matches, id: \.self) { index in
            entry(index)
          }
          .listStyle(.plain)
          .scrollDismissesKeyboard(.immediately)
          .overlay {
            if !searching && matches.isEmpty {
              MediaEmptyState("没有找到匹配的章节", systemImage: "text.magnifyingglass")
            }
          }
          .task(id: query) {
            searching = true
            guard let result = try? await NovelText.matches(units, query: query),
              !Task.isCancelled
            else { return }
            matches = result
            searching = false
            await Task.yield()
            guard !Task.isCancelled, let first = result.first else { return }
            if query.isEmpty {
              proxy.scrollTo(current, anchor: .center)
            } else {
              proxy.scrollTo(first, anchor: .top)
            }
          }
        }
      }
      .navigationTitle("章节目录")
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("关闭") { dismiss() } }
      }
    }
    #if os(macOS)
      .frame(minWidth: 340, idealWidth: 420, minHeight: 340, idealHeight: 500)
    #endif
  }

  private func entry(_ index: Int) -> some View {
    let unit = units[index]
    return Button {
      dismiss()
      select(index)
    } label: {
      HStack(spacing: 12) {
        Text("\(index + 1)").monospacedDigit().foregroundStyle(.secondary)
        VStack(alignment: .leading, spacing: 4) {
          if !unit.group.isEmpty {
            Text(unit.group).font(.caption).foregroundStyle(.secondary)
          }
          Text(unit.title).lineLimit(2).multilineTextAlignment(.leading)
        }
        Spacer()
        if index == current {
          Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true)
        }
      }
      .frame(minHeight: MediaMetrics.height)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityAddTraits(index == current ? .isSelected : [])
  }
}
