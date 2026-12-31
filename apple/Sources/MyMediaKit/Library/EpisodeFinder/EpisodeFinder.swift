import MyMediaUI
import SwiftUI

struct EpisodeFinder: View {
  let catalog: CatalogClient
  let current: Clip
  let episodes: [Clip]
  let window: EpisodeWindow
  let select: (String) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var query = ""
  @State private var status = EpisodeIndex.Status.all
  @State private var index: EpisodeIndex?
  @State private var failed = false
  @State private var attempt = 0

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      VStack(spacing: 12) {
        HStack(spacing: 10) {
          MediaHeading("找集").fixedSize()
          Text(current.series).lineLimit(1).foregroundStyle(.secondary)
          Spacer()
          #if os(macOS)
            PanelCloseButton(title: "关闭找集") { dismiss() }
          #else
            Button("关闭", systemImage: "xmark") { dismiss() }.buttonStyle(MediaButtonStyle(.icon))
          #endif
        }
        MediaSearchField("集号、S02E03 或分集标题", text: $query)
          .onSubmit {
            guard let row = index?.uniqueMatch(query: query, status: status) else { return }
            choose(row)
          }
        MediaChoiceGroup(
          "观看状态", selection: $status,
          options: EpisodeIndex.Status.allCases.map { ($0, $0.rawValue) })
      }.padding(16)
      Divider()
      Group {
        if let index {
          results(index.results(query: query, status: status))
        } else if failed {
          MediaEmptyState("未能载入完整分集", systemImage: "icloud.slash") {
            Button("重试") { attempt += 1 }
          }
        } else {
          MediaLoading("正在读取分集")
        }
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    #if os(macOS)
      .mediaPanelSize(500, 550).mediaPanelTheme()
    #endif
    .task(id: attempt) {
      failed = false
      do {
        let result = try await EpisodeIndex.load(
          catalog: catalog, current: current, episodes: episodes, window: window)
        try Task.checkCancellation()
        index = result
      } catch {
        if !Task.isCancelled { failed = true }
      }
    }
  }

  @ViewBuilder private func results(_ matches: [EpisodeSection]) -> some View {
    if matches.isEmpty {
      MediaEmptyState("没有匹配的分集", systemImage: "magnifyingglass") {
        if !query.isEmpty || status != .all {
          Button("清除筛选") {
            query = ""
            status = .all
          }
        }
      }
    } else {
      List {
        ForEach(matches) { season in
          Section {
            ForEach(season.items, id: \.id) { row in
              result(row)
            }
          } header: {
            let title = season.id.isEmpty ? "未分季" : season.title
            Text("\(title) · \(season.items.count) 集")
          }
        }
      }.listStyle(.plain).scrollDismissesKeyboard(.immediately)
    }
  }

  private func choose(_ row: Clip) {
    select(row.id)
    dismiss()
  }

  private func result(_ row: Clip) -> some View {
    let selected = row.id == current.id
    return Button {
      choose(row)
    } label: {
      HStack(spacing: 10) {
        Text(row.episodeCaption).lineLimit(2).multilineTextAlignment(.leading)
        Spacer()
        if selected {
          Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true)
        }
        Text(row.playable ? ClipProgress(item: row).label : "不可播放")
          .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
      }
      .frame(minHeight: MediaMetrics.height).contentShape(Rectangle())
    }.buttonStyle(MediaCardButtonStyle())
      .accessibilityAddTraits(selected ? .isSelected : [])
      .accessibilityHint("选择后可在详情页查看本集")
  }
}
