import MyMediaUI
import SwiftUI

struct ContinuingShelf: View {
  let row: HomeRow
  let store: ShelfStore
  let items: [Clip]
  let loading: Bool
  @State var filter = ContinuingFilter()
  @AppStorage("resumeBack") private var back = 5
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var position = ScrollPosition(idType: String.self)

  private var grid: HomeRow {
    var grid = row
    grid.grid = true
    return grid
  }

  var body: some View {
    let estimates = items.reduce(into: [String: WatchTime]()) { result, item in
      result[item.id] = WatchTime(item, server: store.client.address, back: back)
    }
    let results = filter.results(in: items, estimates: estimates)
    ScrollView {
      VStack(alignment: .leading, spacing: 16) {
        if !items.isEmpty {
          controls(count: results.count)
          HomeCards(row: grid, store: store, items: results, estimates: estimates)
        }
        if loading {
          MediaLoading().frame(maxWidth: .infinity)
        } else if items.isEmpty {
          MediaEmptyState("暂无可继续观看的影片", systemImage: "play.circle")
        } else if results.isEmpty {
          MediaEmptyState(
            "没有符合条件的影片", systemImage: "magnifyingglass",
            description: filter.minutes == nil ? nil : Text("限时筛选只显示能估算用时的可播影片。")
          ) {
            Button("清除筛选") { filter = ContinuingFilter() }
          }
        }
      }.padding(16)
    }
    .background { Wallpaper() }
    .scrollDismissesKeyboard(.immediately)
    .scrollPosition($position)
    .onChange(of: filter) { position.scrollTo(edge: .top) }
    .mediaPage().navigationTitle(row.title.isEmpty ? row.id.rawValue : row.title)
  }

  private func controls(count: Int) -> some View {
    VStack(alignment: .leading, spacing: 10) {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 16) {
          search.frame(minWidth: 240, maxWidth: 400)
          Spacer(minLength: 0)
          choices.fixedSize()
        }
        VStack(spacing: 8) {
          search
          choices
        }
      }
      Text("\(count) 项 · 按本机倍速和续播回退估算用时")
        .font(.caption).foregroundStyle(.secondary)
    }
  }

  private var search: some View {
    MediaSearchField("搜索片名或分集", text: $filter.search)
  }

  private var choices: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
      : AnyLayout(HStackLayout(spacing: 12))
    return layout {
      Menu {
        Picker("预计用时", selection: $filter.minutes) {
          Text("不限时长").tag(Int?.none)
          ForEach([15, 30, 45, 60, 90], id: \.self) { minutes in
            Text("\(minutes) 分钟内").tag(Optional(minutes))
          }
        }.pickerStyle(.inline).labelsHidden()
      } label: {
        Label(filter.minutes.map { "\($0) 分钟内" } ?? "不限时长", systemImage: "timer")
      }.fixedSize().frame(minHeight: MediaMetrics.height)
      if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
      Menu {
        Picker("排序", selection: $filter.order) {
          ForEach(ContinuingFilter.Order.allCases, id: \.self) { order in
            Text(order.rawValue).tag(order)
          }
        }.pickerStyle(.inline).labelsHidden()
      } label: {
        Label(filter.order.rawValue, systemImage: "arrow.up.arrow.down")
      }.fixedSize().frame(minHeight: MediaMetrics.height)
    }
  }
}
