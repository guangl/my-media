import MyMediaUI
import SwiftUI

struct DownloadFilters: View {
  @Binding var query: DownloadQuery
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading))
      : AnyLayout(HStackLayout(spacing: 8))
    layout {
      Menu {
        Picker("下载状态", selection: $query.status) {
          ForEach(DownloadQuery.Status.allCases, id: \.self) { status in
            Text(status.rawValue).tag(status)
          }
        }.pickerStyle(.inline).labelsHidden()
      } label: {
        Label(query.status.rawValue, systemImage: "line.3.horizontal.decrease.circle")
      }
      .accessibilityLabel("下载状态").accessibilityValue(query.status.rawValue)
      if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
      Menu {
        Picker("排序", selection: $query.order) {
          ForEach(DownloadQuery.Order.allCases, id: \.self) { order in
            Text(order.rawValue).tag(order)
          }
        }.pickerStyle(.inline).labelsHidden()
      } label: {
        Label(query.order.rawValue, systemImage: "arrow.up.arrow.down")
      }
      .accessibilityLabel("排序").accessibilityValue(query.order.rawValue)
    }
    .font(.subheadline.weight(.medium))
    .frame(maxWidth: .infinity, minHeight: MediaMetrics.height, alignment: .leading)
  }
}

struct DownloadEmptyResults: View {
  @Binding var query: DownloadQuery
  let loading: Bool

  var body: some View {
    if loading {
      MediaLoading()
    } else if query.term.isEmpty && query.status == .all {
      MediaEmptyState(
        "暂无下载", systemImage: "arrow.down.circle",
        description: Text("在影片详情页点下载，即可在这里离线观看。"))
    } else {
      MediaEmptyState("没有匹配的下载", systemImage: "magnifyingglass") {
        Button("清除筛选") {
          query.search = ""
          query.status = .all
        }
      }
    }
  }
}
