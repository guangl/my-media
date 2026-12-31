import MyMediaUI
import SwiftUI

struct EpisodeFinder: View {
  let catalog: CatalogClient
  let episodes: [Clip]
  let current: Clip
  let totals: [EpisodeWindow.Season]
  let select: (String) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var selectedSeason: String?
  @State private var query = ""
  @State private var status = EpisodeIndex.Status.all
  @State private var loaded: EpisodeSection?
  @State private var failed: String?
  @State private var retry = 0

  var body: some View {
    let seasons = totals.isEmpty ? EpisodeSection.group(episodes).map(\.id) : totals.map(\.season)
    let season = selectedSeason ?? current.season
    let index = EpisodeIndex(current: current, season: season, episodes: episodes, totals: totals)
    let rows = loaded.flatMap { $0.id == season ? $0.items : nil } ?? index.local
    let loading = index.incomplete && loaded?.id != season && failed != season
    let matches = EpisodeIndex.matches(rows, query: query, status: status)
    NavigationStack {
      VStack(spacing: 12) {
        HStack {
          if seasons.count > 1 {
            Picker("季", selection: Binding(get: { season }, set: { selectedSeason = $0 })) {
              ForEach(seasons, id: \.self) { key in
                Text(EpisodeSection(id: key, items: []).title).tag(key)
              }
            }.pickerStyle(.menu).labelsHidden().fixedSize()
          }
          MediaSearchField("集号或分集标题", text: $query, loading: loading)
        }
        MediaChoiceGroup(
          "观看状态", selection: $status,
          options: EpisodeIndex.Status.allCases.map { ($0, $0.rawValue) })
        if failed == season {
          MediaNotice("未能加载完整分集，仅显示已有内容。", .warning) {
            MediaRetry { retry += 1 }
          }
        }
        results(matches, loading: loading)
      }
      .padding(.horizontal, 18).padding(.top, 12)
      .navigationTitle("查找分集")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("关闭", systemImage: "xmark") { dismiss() }
        }
      }
    }
    #if os(macOS)
      .mediaPanelSize(480, 540)
    #endif
    .mediaPanelTheme()
    .task(id: [season, String(retry)]) {
      failed = nil
      guard index.incomplete, loaded?.id != season else { return }
      do {
        let items = try await index.load(fetch: catalog.fetch)
        guard !Task.isCancelled else { return }
        loaded = EpisodeSection(id: season, items: items)
      } catch {
        if !Task.isCancelled { failed = season }
      }
    }
  }

  @ViewBuilder private func results(_ rows: [Clip], loading: Bool) -> some View {
    if rows.isEmpty {
      if loading {
        MediaLoading("正在加载分集").frame(maxHeight: .infinity)
      } else {
        MediaEmptyState("没有匹配的分集", systemImage: "magnifyingglass") {
          if !query.isEmpty || status != .all {
            Button("清除筛选") {
              query = ""
              status = .all
            }
          }
        }.frame(maxHeight: .infinity)
      }
    } else {
      ScrollViewReader { proxy in
        ScrollView {
          LazyVStack(spacing: 4) {
            ForEach(rows, id: \.id) { row in
              episode(row).id(row.id)
            }
          }.padding(.vertical, 4)
        }
        .scrollDismissesKeyboard(.immediately)
        .onChange(of: rows.first?.id, initial: true) {
          if query.isEmpty, status == .all, rows.contains(where: { $0.id == current.id }) {
            proxy.scrollTo(current.id, anchor: .center)
          } else if let first = rows.first {
            proxy.scrollTo(first.id, anchor: .top)
          }
        }
      }
    }
  }

  private func episode(_ row: Clip) -> some View {
    let active = row.id == current.id
    return Button {
      select(row.id)
      dismiss()
    } label: {
      HStack(spacing: 12) {
        VStack(alignment: .leading, spacing: 4) {
          Text(row.episodeLabel.isEmpty ? row.display : row.episodeLabel)
            .font(.body.weight(.medium)).lineLimit(2)
          Text(
            [ClipProgress(item: row).label, row.episodeBlock].compactMap { $0 }.joined(
              separator: " · ")
          )
          .font(.caption).foregroundStyle(.secondary)
        }
        Spacer()
        if active { Image(systemName: "checkmark.circle.fill").foregroundStyle(.tint) }
      }
      .padding(12)
      .background(.tint.opacity(active ? 0.12 : 0), in: .rect(cornerRadius: 12))
      .contentShape(Rectangle())
    }
    .buttonStyle(MediaCardButtonStyle())
    .accessibilityAddTraits(active ? .isSelected : [])
    .accessibilityHint("在详情页选中本集")
  }
}
