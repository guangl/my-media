import MyMediaUI
import SwiftUI

struct DownloadFilterMenu: View {
  @Binding var filters: DownloadFilters

  var body: some View {
    let active = filters != DownloadFilters()
    Menu {
      Picker("下载状态", selection: $filters.transfer) {
        ForEach(DownloadFilters.Transfer.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
      Picker("观看进度", selection: $filters.viewing) {
        ForEach(DownloadFilters.Viewing.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
      Picker("排序", selection: $filters.order) {
        ForEach(DownloadFilters.Order.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
      if active {
        Divider()
        Button("恢复默认", systemImage: "arrow.counterclockwise") { filters = DownloadFilters() }
      }
    } label: {
      Label(
        "筛选与排序",
        systemImage: active
          ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle"
      ).labelStyle(.iconOnly)
    }
    .pickerStyle(.menu)
    .accessibilityValue(active ? filters.summary : "默认")
    .help("筛选与排序")
    #if os(macOS)
      .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
    #endif
  }
}

struct DownloadEmptyState: View {
  @Binding var search: String
  @Binding var filters: DownloadFilters

  let loading: Bool

  var body: some View {
    if loading {
      MediaLoading()
    } else if search.isEmpty && filters.transfer == .all && filters.viewing == .all {
      MediaEmptyState(
        "暂无下载", systemImage: "arrow.down.circle",
        description: Text("在影片详情页点下载，即可在这里离线观看。"))
    } else {
      MediaEmptyState("没有匹配的下载", systemImage: "magnifyingglass") {
        Button("显示全部下载") {
          search = ""
          filters = DownloadFilters()
        }
      }
    }
  }
}

struct DownloadFilterSummary: View {
  @Binding var filters: DownloadFilters

  var body: some View {
    HStack(spacing: 8) {
      Text(filters.summary).foregroundStyle(.secondary)
      Spacer(minLength: 0)
      Button("重置") { filters = DownloadFilters() }
        .buttonStyle(MediaButtonStyle(.inline)).fixedSize()
        .accessibilityLabel("重置下载筛选与排序")
    }
    .font(.subheadline)
    .padding(.vertical, 6)
  }
}
