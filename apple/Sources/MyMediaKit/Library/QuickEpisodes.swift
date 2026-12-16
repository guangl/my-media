import SwiftUI

struct EpisodePages {
  let rows: [Clip]
  private let size = 30

  var rangeHint: String {
    guard let first = rows.first, let last = rows.last else { return "" }
    return first.episode + "–" + last.episode
  }

  var count: Int { (rows.count + size - 1) / size }

  func page(containing id: String) -> Int {
    (rows.firstIndex { $0.id == id } ?? 0) / size
  }

  func range(_ index: Int) -> String {
    let first = index * size
    guard rows.indices.contains(first) else { return "" }
    let lower = rows[first].episode
    let upper = rows[min(rows.count, first + size) - 1].episode
    return lower == upper ? "第 \(lower) 集" : "\(lower)–\(upper) 集"
  }

  func entries(_ index: Int, reversed: Bool) -> [Clip] {
    let start = index * size
    guard rows.indices.contains(start) else { return [] }
    let slice = rows[start...].prefix(size)
    return reversed ? Array(slice.reversed()) : Array(slice)
  }

  func match(_ input: String) -> Clip? {
    let value = input.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !value.isEmpty, value.allSatisfy({ $0.isASCII && $0.isNumber }),
      let number = Int(value)
    else { return nil }
    return rows.first { Int($0.episode) == number }
  }
}

extension Clip {
  @MainActor func downloaded(on client: PlaybackClient) -> Bool {
    guard let store = DownloadStore.shared else { return false }
    _ = store.revision
    guard let copy = try? store.lookup(client.address, item: id) else { return false }
    return store.localFile(copy) != nil
  }

  var episodeBlock: String? {
    playable ? nil : (reason.isEmpty ? "暂不可播" : reason)
  }
}

struct EpisodeNavigation {
  var page: Int
  var located = ""
  var error = ""

  mutating func show(_ index: Int, highlight: String = "") {
    page = index
    located = highlight
    error = ""
  }

  mutating func resolve(
    _ row: Clip?, in pages: EpisodePages, playing: Bool, offline: Bool,
    downloaded: (Clip) -> Bool
  ) -> Clip? {
    guard let row else {
      error = "请输入本季已有的集号 " + pages.rangeHint
      return nil
    }
    if playing, let reason = row.episodeBlock {
      error = "第 \(row.episode) 集 · " + reason
      return nil
    }
    if playing && offline && !downloaded(row) {
      error = "第 \(row.episode) 集尚未下载，离线无法播放"
      return nil
    }
    error = ""
    return row
  }
}

struct QuickEpisodes: View {
  let client: PlaybackClient
  let current: Clip
  let playing: Bool
  let offline: Bool
  let resume: Clip?
  let choose: (Clip) -> Void
  private let pages: EpisodePages
  @Environment(\.dismiss) private var dismiss
  @State private var navigation: EpisodeNavigation
  @State private var reversed = false
  @State private var input = ""
  #if os(macOS)
    private let columns = 6
  #else
    private let columns = 5
  #endif

  init(
    client: PlaybackClient, episodes: [Clip], current: Clip, playing: Bool, offline: Bool = false,
    resume: Clip? = nil, choose: @escaping (Clip) -> Void
  ) {
    self.client = client
    self.current = current
    self.playing = playing
    self.offline = offline
    self.resume = resume
    self.choose = choose
    let section = EpisodeSection(
      id: current.season,
      items: episodes.filter {
        $0.season == current.season && !$0.episode.isEmpty
      })
    let data = EpisodePages(rows: section.representatives(currentID: current.id))
    pages = data
    _navigation = State(initialValue: EpisodeNavigation(page: data.page(containing: current.id)))
  }

  private func confirm(_ row: Clip?) {
    guard
      let target = navigation.resolve(
        row, in: pages, playing: playing, offline: offline,
        downloaded: { $0.downloaded(on: client) }
      )
    else { return }
    dismiss()
    if !playing || current.id != target.id { choose(target) }
  }

  private func submit() { confirm(pages.match(input)) }

  private func locate(_ row: Clip) {
    navigation.show(pages.page(containing: row.id), highlight: row.id)
  }

  private var tools: some View {
    HStack {
      Menu(pages.range(navigation.page)) {
        let indices = Array(0..<pages.count)
        ForEach(reversed ? Array(indices.reversed()) : indices, id: \.self) { index in
          Button(pages.range(index)) {
            navigation.show(index)
          }
        }
      }.frame(maxWidth: .infinity, alignment: .leading)
      Button(reversed ? "倒序" : "正序") { reversed.toggle() }
      if playing {
        Button("返回播放") { dismiss() }
      } else if let resume {
        Button("回到续播集") { confirm(resume) }
      }
    }.buttonStyle(.bordered)
  }

  private func cell(_ row: Clip) -> some View {
    let active = current.id == row.id
    let local = row.downloaded(on: client)
    let blocked = !row.playable || (offline && !local)
    let marks = blocked ? "—" : (row.progress.watched ? "✓" : "") + (local ? "↓" : "")
    return Button {
      confirm(row)
    } label: {
      Text(row.episode).font(.headline).lineLimit(1).minimumScaleFactor(0.6)
        .frame(maxWidth: .infinity, minHeight: 44)
        .foregroundStyle(active ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
        .background(.primary.opacity(navigation.located == row.id ? 0.18 : 0.075))
        .overlay(alignment: .topTrailing) {
          Text(marks).font(.caption2).foregroundStyle(.tint).padding(2)
        }
        .overlay(alignment: .bottom) {
          if !row.progress.watched, let fraction = ClipProgress(item: row).fraction {
            ProgressView(value: fraction).progressViewStyle(.linear)
          }
        }
        .clipShape(.rect(cornerRadius: 9))
        .overlay {
          if active { RoundedRectangle(cornerRadius: 9).stroke(.tint, lineWidth: 2) }
        }
    }.buttonStyle(.plain)
      .accessibilityLabel("第 \(row.episode) 集")
      .accessibilityValue(blocked ? "暂不可播" : ClipProgress(item: row).label + (local ? " 已下载" : ""))
      .accessibilityAddTraits(active ? .isSelected : [])
  }

  var body: some View {
    VStack(spacing: 14) {
      HStack {
        Text("快速选集 · " + EpisodeSection(id: current.season, items: []).title).font(.title3.bold())
        Spacer()
        Button("关闭", systemImage: "xmark") { dismiss() }.labelStyle(.iconOnly)
          .buttonStyle(.bordered).buttonBorderShape(.circle)
      }
      ScrollView {
        VStack(spacing: 14) {
          HStack {
            TextField("输入集数 " + pages.rangeHint, text: $input).textFieldStyle(.roundedBorder)
              .onSubmit(
                submit
              )
              #if os(iOS)
                .keyboardType(.numberPad)
              #endif
            Button("直达", action: submit).buttonStyle(.borderedProminent)
          }
          if !navigation.error.isEmpty { Text(navigation.error).foregroundStyle(.red) }
          if pages.rows.isEmpty {
            Text("暂无可选分集")
          } else {
            tools
            LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: columns), spacing: 8)
            {
              ForEach(pages.entries(navigation.page, reversed: reversed), id: \.id) { row in
                cell(row)
              }
            }.padding(2)
            if pages.count > 1, let latest = pages.rows.last {
              HStack {
                Button("定位所选 · " + current.episode) { locate(current) }
                Spacer()
                Button("最新 · " + latest.episode) { locate(latest) }
              }.buttonStyle(.bordered)
            }
            Text((playing ? "选集后立即播放" : "选集后查看详情") + " · ✓ 已看　↓ 已下载　— 暂不可播")
              .font(.caption).foregroundStyle(.secondary)
          }
        }
      }
    }.padding(20)
      #if os(macOS)
        .frame(width: 540, height: 548)
      #else
        .presentationDetents([.height(620), .large])
      #endif
  }
}

extension EpisodeSection {
  static func load(client: PlaybackClient, library: String, clip: Clip) async throws
    -> (rows: [Clip], last: Clip?)
  {
    try await load(library: library, clip: clip) { request in
      try await StatusClient.client(client.address).catalog(request: request).result.get()
    }
  }

  static func load(
    library: String, clip: Clip,
    fetch: (Mymedia_V1_CatalogRequest) async throws -> Mymedia_V1_CatalogResponse
  ) async throws -> (rows: [Clip], last: Clip?) {
    guard !clip.series.isEmpty else { return ([], nil) }
    var req = Mymedia_V1_CatalogRequest()
    req.libraryID = library
    req.skipStats = true
    req.includeProgress = true
    req.exactSeries = clip.series
    req.query = clip.series
    req.sort = "last_watch_desc"
    var items: [Clip] = []
    var seen = Set<String>()
    repeat {
      try Task.checkCancellation()
      let page = try await fetch(req)
      for row in page.items where row.series == clip.series {
        guard clip.workKey.isEmpty || row.workKey.isEmpty || row.workKey == clip.workKey,
          seen.insert(row.id).inserted
        else { continue }
        items.append(row)
      }
      req.after = page.next
    } while !req.after.isEmpty
    try Task.checkCancellation()
    let recent = items.first { $0.progress.position > 0 || $0.progress.watched }
    let last = recent.flatMap { anchor in
      items.first { $0.id == anchor.progress.itemID } ?? anchor
    }
    let rows = items.sorted { lhs, rhs in
      let left = (Int(lhs.season) ?? 0, Int(lhs.episode) ?? 0, lhs.path)
      let right = (Int(rhs.season) ?? 0, Int(rhs.episode) ?? 0, rhs.path)
      return left < right
    }
    return (rows, last)
  }

  static func destination(after last: Clip, in rows: [Clip]) -> Clip {
    guard last.progress.watched, let numberInSeason = Int(last.episode), numberInSeason < Int.max,
      let index = rows.firstIndex(where: { $0.id == last.id })
    else { return last }
    let remainder = rows.dropFirst(index + 1).drop {
      $0.season == last.season && $0.episode == last.episode
    }
    guard let next = remainder.first, let number = Int(next.episode) else { return last }
    if next.season == last.season {
      guard number == numberInSeason + 1 else { return last }
    } else {
      guard number == 1, let previous = Int(last.season), previous < Int.max,
        Int(next.season) == previous + 1
      else { return last }
    }
    return remainder.first { $0.season == next.season && $0.episode == next.episode && $0.playable }
      ?? last
  }
}
