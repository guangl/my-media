import SwiftUI

struct WorkBrowser: View {
  let client: PlaybackClient
  var searching = false
  var favorites = false
  @State var kind = ""
  @State private var term = ""
  @State private var offset = 0
  @State private var recent: [String] = []
  @State private var advanced = false
  @FocusState private var focused: Bool
  private var searches: RecentSearches { RecentSearches(address: client.address) }

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Picker("类型", selection: $kind) {
          Text("全部").tag("")
          ForEach(WorkGroup.kinds, id: \.self) { key in
            Text(WorkGroup.labels[key] ?? key).tag(key)
          }
        }.pickerStyle(.segmented).labelsHidden().frame(maxWidth: 460)
        Spacer(minLength: 0)
      }.padding(.horizontal, Cinema.inset).padding(.vertical, 12)
      WorkWall(
        client: client,
        query: WorkQuery(
          search: term.trimmingCharacters(in: .whitespacesAndNewlines), kind: kind,
          favorites: favorites, offset: offset), offset: $offset)
    }
    .background { Wallpaper() }
    .navigationTitle(favorites ? "收藏的作品" : searching ? "搜索" : "作品")
    .searchable(text: $term, prompt: "作品名、别名或拼音")
    .searchFocused($focused)
    .searchSuggestions {
      if term.isEmpty && !recent.isEmpty {
        SearchSuggestions(terms: recent) { recent = searches.clear() }
      }
    }
    .onSubmit(of: .search) { recent = searches.remember(term) }
    .onAppear { recent = searches.values }
    .onChange(of: kind) { offset = 0 }
    .onChange(of: term) { offset = 0 }
    .task { if searching { focused = true } }
    .toolbar {
      Button("高级搜索与媒体库", systemImage: "slider.horizontal.3") { advanced = true }
    }
    .sheet(isPresented: $advanced) {
      MediaHome(address: client.address, searching: !term.isEmpty, initialSearch: term)
        .safeAreaInset(edge: .bottom) {
          Button("完成") { advanced = false }.padding()
        }
        #if os(macOS)
          .frame(minWidth: 680, minHeight: 480)
        #endif
    }
  }
}

struct WorkWall: View {
  let client: PlaybackClient
  let query: WorkQuery
  @Binding var offset: Int
  var limit: Int?
  var grid = true
  @Environment(\.cinemaStyle) private var style
  @State private var page: WorkPage?
  @State private var covers: [String: Clip] = [:]
  @State private var failed = false
  @State private var retry = 0

  var body: some View {
    Group {
      if failed {
        Button("作品加载失败，重试") { retry += 1 }
      } else if let page {
        if limit != nil {
          if grid {
            posters(page)
          } else {
            ScrollView(.horizontal, showsIndicators: false) {
              LazyHStack(alignment: .top, spacing: CGFloat(style.spacing)) { cards(page) }
            }
          }
        } else {
          ScrollView {
            if page.groups.isEmpty {
              ContentUnavailableView(
                "未找到作品", systemImage: "film.stack",
                description: Text("可在右上角使用高级搜索，按拼音、人物或分集查找。"))
            } else {
              posters(page)
            }
            if offset > 0 || page.more {
              HStack {
                Button("上一页") { offset = max(0, offset - 40) }.disabled(offset == 0)
                Text("第 \(offset / 40 + 1) 页")
                Button("下一页") { offset += 40 }.disabled(!page.more)
              }.padding()
            }
          }.padding(.horizontal, Cinema.inset).id(query.offset)
        }
      } else {
        ProgressView()
      }
    }
    .frame(maxWidth: .infinity, maxHeight: limit == nil ? .infinity : nil)
    .task(id: LoadKey(query: query, retry: retry)) { await load() }
  }

  private func posters(_ page: WorkPage) -> some View {
    LazyVGrid(
      columns: PosterLayout().columns(
        grid: true, spacing: CGFloat(style.spacing),
        themeWidth: style.posterWidth), spacing: CGFloat(style.spacing)
    ) { cards(page) }
  }

  @ViewBuilder private func cards(_ page: WorkPage) -> some View {
    ForEach(page.groups.prefix(limit ?? 40)) { work in
      if let member = work.cover(kind: query.kind, favorites: query.favorites) {
        NavigationLink {
          WorkDetail(client: client, item: member.id)
        } label: {
          VStack(alignment: .leading, spacing: 6) {
            Color.secondary.opacity(0.12).aspectRatio(2 / 3, contentMode: .fit)
              .overlay {
                WorkArtwork(
                  client: client, clip: covers[member.id], title: work.display, kind: member.kind)
              }
              .clipShape(.rect(cornerRadius: CGFloat(style.radius)))
            Text(work.display).font(
              .headline
            ).lineLimit(1)
            Text(work.subtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
          }.frame(width: grid ? nil : CGFloat(style.posterWidth ?? 150), alignment: .leading)
        }.buttonStyle(.plain)
      }
    }
  }

  private struct LoadKey: Equatable {
    let query: WorkQuery
    let retry: Int
  }

  private func load() async {
    failed = false
    do {
      if !query.search.isEmpty { try await Task.sleep(for: .milliseconds(300)) }
      let result = try await client.works(query)
      let ids = result.groups.prefix(limit ?? 40).compactMap {
        $0.cover(kind: query.kind, favorites: query.favorites)?.id
      }
      let clips = (try? await client.clips(ids)) ?? []
      try Task.checkCancellation()
      covers = Dictionary(clips.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
      page = result
    } catch {
      if !Task.isCancelled { failed = true }
    }
  }
}
