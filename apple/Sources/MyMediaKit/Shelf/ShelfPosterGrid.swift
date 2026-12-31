import MyMediaUI
import SwiftUI

struct HomePlaceholder: View {
  let banner: Bool
  @Environment(\.cinemaStyle) private var style

  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      if banner {
        VStack(alignment: .leading, spacing: 14) {
          Text("本周精选 · 影片标题").font(.largeTitle.bold())
          Text("影片年份和类型").font(.subheadline)
          Capsule().fill(.primary.opacity(0.1)).frame(width: 150, height: 42)
        }
        .padding(.horizontal, Cinema.inset).padding(.bottom, 30)
        .frame(maxWidth: .infinity, alignment: .leading)
        .homeBannerFrame()
        .background(
          LinearGradient(
            colors: [.primary.opacity(0.12), .clear],
            startPoint: .top, endPoint: .bottom))
      }
      VStack(alignment: .leading, spacing: 14) {
        MediaHeading("最近入库")
        ScrollView(.horizontal, showsIndicators: false) {
          LazyHStack(spacing: CGFloat(style.spacing)) {
            ForEach(0..<10, id: \.self) { _ in
              VStack(alignment: .leading, spacing: 7) {
                RoundedRectangle(cornerRadius: CGFloat(style.radius))
                  .fill(.primary.opacity(0.08)).aspectRatio(PosterLayout.aspect, contentMode: .fit)
                Text("影片名称").font(.subheadline)
                Text("更新集数").font(.footnote)
              }.frame(width: CGFloat(style.posterWidth ?? 110), alignment: .leading)
            }
          }
        }
      }.padding(.horizontal, Cinema.inset)
    }
    .redacted(reason: .placeholder).modifier(LoadingPulse(enabled: style.motion))
    .accessibilityElement(children: .ignore).accessibilityLabel("正在加载首页")
  }
}

struct ExpandedShelf: View {
  let row: HomeRow
  let store: ShelfStore
  @State var clips: [String: Clip]
  @State private var loading = true

  var body: some View {
    let items = row.visible(store.data, clips: clips, expanded: true)
    Group {
      if row.id == .continuing {
        ContinuingShelf(row: row, store: store, items: items, loading: loading)
      } else {
        ShelfPosterGrid(row: row, store: store, items: items, loading: loading)
      }
    }
    #if os(iOS)
      .modifier(ShelfPlaybackHost(client: store.client))
    #endif
    .task(id: ViewingChanges.shared.revision(store.client.address)) {
      await store.loadHome()
      guard !Task.isCancelled else { return }
      let ids = row.items(store.data, expanded: true)
      let page = await store.available(ids)
      guard !Task.isCancelled else { return }
      for clip in page { clips[clip.id] = clip }
      loading = false
    }
  }
}

struct ShelfPosterGrid: View {
  let row: HomeRow
  let store: ShelfStore
  let items: [Clip]
  let loading: Bool
  var library: String?
  var summaries: [String: WorkSummary] = [:]
  var groups: [MovieSet] = []
  var retry: (() -> Void)?
  var allowsIndex = true
  var more: (() -> Void)?
  var cursor = ""
  var query: CatalogQuery?
  var batches = 1
  var refreshed = true
  @Environment(\.catalogLocations) private var locations
  @State private var restored = false

  @State private var byTitle = false
  @State private var index = PosterIndex([])
  @State private var position = ScrollPosition(idType: String.self)

  private var sortedByTitle: Bool { byTitle || query?.orderPostersByTitle == true }

  private var showsIndex: Bool {
    row.id != .continuing && index.keys.count > 1
  }

  private func jump(to key: String) {
    guard let id = index.first[key] else { return }
    restored = true
    if !sortedByTitle { byTitle = true }
    position.scrollTo(id: id, anchor: .top)
  }

  private var grid: HomeRow {
    var value = row
    value.grid = true
    return value
  }

  private var ordered: [Clip] {
    guard sortedByTitle, index.ids.count == items.count else { return items }
    let clips = Dictionary(items.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    let sorted = index.ids.compactMap { clips[$0] }
    return sorted.count == items.count ? sorted : items
  }

  var body: some View {
    let titles =
      !allowsIndex || loading || row.id == .continuing ? [] : items.map(PosterIndex.Title.init)
    ScrollView {
      HomeCards(
        row: grid, store: store, items: ordered, library: library, summaries: summaries,
        groups: groups
      )
      .padding(16).padding(.trailing, showsIndex || (library != nil && allowsIndex) ? 12 : 0)
      if let retry {
        MediaRetry("读取片库失败，重试", action: retry)
      } else if loading {
        MediaLoading()
          .onGeometryChange(for: Bool.self) { proxy in
            guard let viewport = proxy.bounds(of: .scrollView) else { return false }
            return viewport.maxY >= -viewport.height
          } action: { nearEnd in
            if nearEnd { more?() }
          }
          .id(cursor)
      } else if items.isEmpty && groups.isEmpty {
        MediaEmptyState("暂无可用内容", systemImage: "film.stack")
      }
    }
    .scrollDismissesKeyboard(.immediately)
    .scrollPosition($position)
    .onChange(
      of: [refreshed, showsIndex, byTitle, loading, index.ids.count == items.count], initial: true
    ) {
      guard refreshed, !restored, let query, let saved = locations?.read(query) else { return }
      if sortedByTitle && (loading || index.ids.count != items.count) { return }
      if saved.byTitle && !sortedByTitle && showsIndex {
        byTitle = true
        return
      }
      guard !saved.byTitle || byTitle || (!loading && !index.ids.isEmpty) else { return }
      restored = true
      position.scrollTo(y: saved.offset)
    }
    .onScrollPhaseChange { _, phase, context in
      guard let query, refreshed else { return }
      if phase == .tracking || phase == .interacting { restored = true }
      if phase == .idle, restored {
        locations?.save(
          query, y: context.geometry.contentOffset.y + context.geometry.contentInsets.top,
          batches: batches, byTitle: byTitle)
      }
    }
    .task(id: items.first?.id, priority: .utility) {
      guard let base = URL(string: store.client.address), row.id != .continuing else { return }
      let posters = items.prefix(18).compactMap { item -> URL? in
        let path = item.artwork(width: 480)
        return path.isEmpty ? nil : base.appending(path: path)
      }
      await prefetchArtwork(posters, pixels: 720)
    }
    .overlay(alignment: .trailing) {
      if showsIndex {
        PosterIndexRail(keys: index.keys, jump: jump)
      }
    }
    .task(id: titles) {
      guard !titles.isEmpty else {
        index = PosterIndex([])
        return
      }
      let result = await PosterIndexCache.shared.index(for: titles)
      if !Task.isCancelled { index = result }
    }
    .mediaPage().navigationTitle(row.title.isEmpty ? row.id.rawValue : row.title)
    .toolbar {
      if row.id != .continuing && library == nil {
        Menu {
          Picker(
            "排序",
            selection: Binding(
              get: { byTitle },
              set: {
                byTitle = $0
                position.scrollTo(edge: .top)
              })
          ) {
            Text(row.id == .recent ? "最近入库" : "默认顺序").tag(false)
            Text("按名称").tag(true)
          }
        } label: {
          Label("排序", systemImage: "ellipsis")
        }
      }
    }
  }
}

struct PosterIndexRail: View {
  let keys: [String]
  let jump: (String) -> Void
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @GestureState private var pressing = false
  @State var selection: Int?

  var body: some View {
    let accent = Cinema.link(custom, scheme: scheme)
    GeometryReader { proxy in
      let height = min(proxy.size.height, CGFloat(keys.count) * 15)
      VStack(spacing: 0) {
        ForEach(keys, id: \.self) { key in
          Text(key).font(.system(size: 11, weight: .semibold, design: .rounded))
            .foregroundStyle(selection == keys.firstIndex(of: key) ? Color.primary : accent)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { jump(key) }
        }
      }
      .frame(height: height)
      .contentShape(Rectangle())
      .gesture(
        DragGesture(minimumDistance: 0)
          .updating($pressing) { _, active, _ in active = true }
          .onChanged { value in
            guard
              let index = PosterIndex.offset(
                y: value.location.y, height: height, count: keys.count),
              index != selection
            else { return }
            selection = index
            jump(keys[index])
          }.onEnded { _ in selection = nil }
      )
      .onChange(of: pressing) { if !pressing { selection = nil } }
      .sensoryFeedback(.selection, trigger: selection) { _, new in new != nil }
      .overlay(alignment: .trailing) {
        if let selection, keys.indices.contains(selection) {
          loupe(selection)
            .offset(
              x: -62,
              y: PosterIndex.previewOffset(
                index: selection, count: keys.count, height: height, available: proxy.size.height)
            )
            .animation(
              reduceMotion ? nil : .interactiveSpring(duration: 0.13, extraBounce: 0),
              value: selection
            )
            .transition(
              reduceMotion
                ? .opacity : .scale(scale: 0.65, anchor: .trailing).combined(with: .opacity)
            )
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
      }
      .animation(
        reduceMotion ? .easeOut(duration: 0.1) : .snappy(duration: 0.18), value: selection != nil
      )
      .frame(maxHeight: .infinity)
    }.frame(width: 24)
  }

  private func loupe(_ index: Int) -> some View {
    VStack(spacing: 4) {
      neighbor(index - 1)
      Text(keys[index])
        .font(.system(size: 32, weight: .bold, design: .rounded))
        .foregroundStyle(Cinema.ink(for: custom, scheme: scheme))
        .frame(width: 52, height: 52)
        .background(Cinema.fill(custom, scheme: scheme), in: .circle)
      neighbor(index + 1)
    }
    .frame(width: 66, height: 116)
    .background(.thickMaterial, in: .capsule)
    .overlay { Capsule().stroke(.primary.opacity(0.15), lineWidth: 0.5) }
    .shadow(color: .black.opacity(0.25), radius: 10, y: 3)
    .fixedSize()
  }

  private func neighbor(_ index: Int) -> some View {
    Text(keys.indices.contains(index) ? keys[index] : "")
      .font(.system(size: 15, weight: .semibold, design: .rounded))
      .foregroundStyle(.secondary).frame(height: 19)
  }
}
