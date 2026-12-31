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
  @State private var season: String?
  @State private var status = EpisodeIndex.Status.all
  @State private var loaded: EpisodeIndex?
  @State private var failed = false
  @State private var attempt = 0

  private struct Request: Equatable {
    let season: String?
    let attempt: Int
  }

  var body: some View {
    let local = EpisodeIndex(episodes, current: current)
    let index = loaded?.scoped(to: season)
    let choices =
      window.seasons.isEmpty
      ? (loaded?.scoped(to: nil) ?? local).seasons.map(\.id) : window.seasons.map(\.season)
    VStack(alignment: .leading, spacing: 0) {
      VStack(spacing: 12) {
        HStack(spacing: 10) {
          MediaHeading("查找分集").fixedSize()
          if choices.count > 1 {
            Picker("季", selection: $season) {
              Text("全部季").tag(String?.none)
              ForEach(choices, id: \.self) { key in
                Text(key.isEmpty ? "未分季" : EpisodeSection(id: key, items: []).title).tag(
                  Optional(key))
              }
            }.pickerStyle(.menu).labelsHidden().fixedSize()
          } else {
            Text(current.series).lineLimit(1).foregroundStyle(.secondary)
          }
          Spacer()
          #if os(macOS)
            PanelCloseButton(title: "关闭找集") { dismiss() }
          #else
            Button("关闭", systemImage: "xmark") { dismiss() }.buttonStyle(MediaButtonStyle(.icon))
          #endif
        }
        MediaSearchField("集号、S02E03 或分集标题", text: $query, loading: index == nil && !failed)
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
          VStack {
            MediaNotice("未能加载完整分集，仅显示已有内容。", .warning) {
              MediaRetry { attempt += 1 }
            }.padding(.horizontal)
            results(local.scoped(to: season)?.results(query: query, status: status) ?? [])
          }
        } else {
          MediaLoading("正在读取分集")
        }
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    #if os(macOS)
      .mediaPanelSize(500, 550).mediaPanelTheme()
    #endif
    .task(id: Request(season: season, attempt: attempt)) {
      failed = false
      guard index == nil else { return }
      do {
        let result = try await EpisodeIndex.load(
          catalog: catalog, current: current, episodes: episodes, window: window, season: season)
        try Task.checkCancellation()
        loaded = result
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
      ScrollViewReader { proxy in
        List {
          ForEach(matches) { season in
            Section {
              ForEach(season.items, id: \.id) { row in
                result(row).id(row.id)
              }
            } header: {
              let title = season.id.isEmpty ? "未分季" : season.title
              Text("\(title) · \(season.items.count) 集")
            }
          }
        }.listStyle(.plain).scrollDismissesKeyboard(.immediately)
          .onChange(of: matches.first?.items.first?.id, initial: true) {
            if query.isEmpty, status == .all, matches.contains(where: { $0.id == current.season }) {
              proxy.scrollTo(current.id, anchor: .center)
            } else if let first = matches.first?.items.first {
              proxy.scrollTo(first.id, anchor: .top)
            }
          }
      }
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
        Text(
          [ClipProgress(item: row).label, row.episodeBlock].compactMap { $0 }.joined(
            separator: " · ")
        )
        .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
      }
      .frame(minHeight: MediaMetrics.height).contentShape(Rectangle())
    }.buttonStyle(MediaCardButtonStyle())
      .accessibilityAddTraits(selected ? .isSelected : [])
      .accessibilityHint("选择后可在详情页查看本集")
  }
}
