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
        Text("最近入库").font(.title2.bold())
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
    ShelfPosterGrid(
      row: row, store: store, items: row.visible(store.data, clips: clips, expanded: true),
      loading: loading
    )
    .task {
      let missing = row.items(store.data, expanded: true).filter { clips[$0] == nil }
      for clip in await store.available(missing) { clips[clip.id] = clip }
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
        Button("读取片库失败，重试", action: retry)
      } else if loading {
        ProgressView()
          .onGeometryChange(for: Bool.self) { proxy in
            guard let viewport = proxy.bounds(of: .scrollView) else { return false }
            return viewport.maxY >= -viewport.height
          } action: { nearEnd in
            if nearEnd { more?() }
          }
          .id(cursor)
      } else if items.isEmpty && groups.isEmpty {
        ContentUnavailableView("暂无可用内容", systemImage: "film.stack")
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

// Keep only IDs and titles here. Updated progress and artwork still come from the live page.
actor PosterIndexCache {
  static let shared = PosterIndexCache()
  private var recent: [(titles: [PosterIndex.Title], index: PosterIndex)] = []

  func index(for titles: [PosterIndex.Title]) async -> PosterIndex {
    if let hit = recent.first(where: { $0.titles == titles }) { return hit.index }
    guard !Task.isCancelled else { return PosterIndex([]) }
    let result: PosterIndex
    if titles.count < 256 {
      result = PosterIndex(titles: titles)
    } else {
      // Keep conversion bounded and assemble chunks in input order for equal titles.
      let size = (titles.count + 3) / 4
      let names = await withTaskGroup(of: (Int, [String]).self) { group in
        for start in stride(from: 0, to: titles.count, by: size) {
          group.addTask {
            (start, PosterIndex.transliterate(titles[start..<min(start + size, titles.count)]))
          }
        }
        var chunks = [[String]](repeating: [], count: 4)
        for await (start, values) in group { chunks[start / size] = values }
        return chunks.flatMap { $0 }
      }
      guard !Task.isCancelled else { return PosterIndex([]) }
      result = PosterIndex(titles: titles, names: names)
    }
    if titles.count <= 5000 {
      if recent.count == 3 { recent.removeFirst() }
      recent.append((titles, result))
    }
    return result
  }
}

struct PosterIndex: Sendable {
  struct Title: Equatable, Sendable {
    let id: String
    let text: String

    init(_ clip: Clip) {
      id = clip.id
      text = clip.title.isEmpty ? clip.series : clip.title
    }
  }

  let ids: [String]
  let keys: [String]
  let first: [String: String]

  init(_ clips: [Clip]) {
    self.init(titles: clips.map(Title.init))
  }

  static func transliterate(_ titles: ArraySlice<Title>) -> [String] {
    // Amortize ICU setup while keeping each title's word boundaries intact.
    let texts = titles.map(\.text)
    let converted = texts.joined(separator: "\n").applyingTransform(.toLatin, reverse: false)?
      .components(separatedBy: "\n")
    if let converted, converted.count == titles.count {
      return converted
    } else {
      return texts.map { $0.applyingTransform(.toLatin, reverse: false) ?? $0 }
    }
  }

  init(titles: [Title], names: [String]? = nil) {
    let entries = zip(titles, names ?? Self.transliterate(titles[...])).map { clip, latin in
      let name = latin.folding(options: [.diacriticInsensitive, .widthInsensitive], locale: nil)
        .uppercased().drop(while: { !$0.isLetter && !$0.isNumber })
      let key = name.first.flatMap { $0.isASCII && $0.isLetter ? String($0) : nil } ?? "#"
      return (id: clip.id, key: key, name: String(name))
    }.sorted { left, right in
      if left.key != right.key { return left.key < right.key }
      return left.name.localizedStandardCompare(right.name) == .orderedAscending
    }
    ids = entries.map(\.id)
    var starts: [String: String] = [:]
    for entry in entries where starts[entry.key] == nil { starts[entry.key] = entry.id }
    first = starts
    keys = starts.keys.sorted()
  }

  static func previewOffset(index: Int, count: Int, height: CGFloat, available: CGFloat) -> CGFloat
  {
    guard count > 0 else { return 0 }
    let center = (CGFloat(index) + 0.5) * height / CGFloat(count) - height / 2
    let limit = max(0, (available - 124) / 2)
    return min(limit, max(-limit, center))
  }

  static func offset(y position: CGFloat, height: CGFloat, count: Int) -> Int? {
    guard count > 0, height > 0 else { return nil }
    return min(count - 1, max(0, Int(position / height * CGFloat(count))))
  }
}

struct PosterIndexRail: View {
  let keys: [String]
  let jump: (String) -> Void
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @GestureState private var pressing = false
  @State var selection: Int?

  var body: some View {
    GeometryReader { proxy in
      let height = min(proxy.size.height, CGFloat(keys.count) * 15)
      VStack(spacing: 0) {
        ForEach(keys, id: \.self) { key in
          Text(key).font(.system(size: 11, weight: .semibold, design: .rounded))
            .foregroundStyle(
              selection == keys.firstIndex(of: key) ? Color.primary : Color.accentColor
            )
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
        .foregroundStyle(.black)
        .frame(width: 52, height: 52)
        .background(Cinema.accent, in: .circle)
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
