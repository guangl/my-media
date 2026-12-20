import Foundation
import SwiftUI

struct WatchCandidate: Decodable, Identifiable, Equatable {
  let id: String
  let season: String
  let episode: String
  let title: String
  let air: String?
  let label: String
  let kind: String
  let primaryWork: Bool
  let filename: String
  var linkedRelation: String?

  private var tags: String { (title + " " + label + " " + filename).uppercased() }

  var relation: String {
    if ["总集篇", "總集篇", "RECAP"].contains(where: tags.contains) { return "总集篇" }
    if let linkedRelation, linkedRelation != "关联作品" { return linkedRelation }
    if kind == "movie" || tags.contains("剧场版") || tags.contains("劇場版") { return "剧场版" }
    if ["前传", "前傳"].contains(where: tags.contains) { return "前传" }
    if tags.contains("续作") || tags.contains("續作") { return "续作" }
    if tags.contains("外传") || tags.contains("外傳") { return "外传" }
    if tags.contains("OVA") { return "OVA" }
    if tags.contains("OAD") { return "OAD" }
    if Int(season) == 0 || tags.contains("特别篇") { return "特别篇" }
    return primaryWork ? "正篇" : "关联作品"
  }

  var special: Bool { ["特别篇", "OVA", "OAD"].contains(relation) || Int(season) == 0 }
  var display: String {
    [title, episode.isEmpty ? "" : "S" + season + " E" + episode, label]
      .filter { !$0.isEmpty }.joined(separator: " · ")
  }
  var rowTitle: String {
    let number =
      episode.isEmpty
      ? "" : (season.isEmpty ? "第 " + episode + " 集" : "S" + season + " E" + episode)
    let name = primaryWork && !number.isEmpty ? "" : title
    return [name, number, label == name ? "" : label].filter { !$0.isEmpty }.joined(
      separator: " · ")
  }

  private var story: Int {
    switch relation {
    case "前传": 0
    case "正篇": 1
    case "续作": 3
    default: 2
    }
  }
  static func precedes(_ lhs: Self, _ rhs: Self, byAir: Bool) -> Bool {
    let dates = (lhs.air ?? "9999", rhs.air ?? "9999")
    if byAir && dates.0 != dates.1 { return dates.0 < dates.1 }
    return (lhs.story, Int(lhs.season) ?? 0, Int(lhs.episode) ?? 0, dates.0, lhs.id)
      < (rhs.story, Int(rhs.season) ?? 0, Int(rhs.episode) ?? 0, dates.1, rhs.id)
  }

  static func fetch(_ client: PlaybackClient, item: String) async throws -> [Self] {
    guard let url = URL(string: client.address)?.appending(path: "api/watch-order/" + item)
    else { throw URLError(.badURL) }
    let (data, response) = try await URLSession.shared.data(from: url)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode([Self].self, from: data)
  }
}

struct WatchSelection: Equatable {
  var rows: [WatchCandidate] = []
  var omitted = Set<String>()
  var skipSpecials = false
  var skipRecaps = false
  enum Ordering { case air, story }
  var ordering: Ordering? = .air
  var title = ""
  func skipped(_ row: WatchCandidate) -> Bool {
    (skipSpecials && row.special) || (skipRecaps && row.relation == "总集篇")
  }

  func includes(_ row: WatchCandidate) -> Bool {
    !skipped(row) && !omitted.contains(row.id)
  }

  var allSelected: Bool { rows.allSatisfy { skipped($0) || includes($0) } }

  mutating func toggleAll() {
    let ids = rows.filter { !skipped($0) }.map(\.id)
    if allSelected { omitted.formUnion(ids) } else { omitted.subtract(ids) }
  }

  mutating func shift(_ id: String, by step: Int) {
    guard let index = rows.firstIndex(where: { $0.id == id }), rows.indices.contains(index + step)
    else { return }
    rows.swapAt(index, index + step)
    ordering = nil
  }

  var playlist: Playlist {
    var list = Playlist.new(rows.filter(includes).map(\.id))
    list.title = title
    return list
  }

  mutating func sortRows(by preset: Ordering) {
    ordering = preset
    let byAir = preset == .air
    rows.sort { WatchCandidate.precedes($0, $1, byAir: byAir) }
  }

  mutating func move(_ source: IndexSet, to destination: Int) {
    rows.move(fromOffsets: source, toOffset: destination)
    ordering = nil
  }

  mutating func toggle(_ id: String) {
    if !omitted.insert(id).inserted { omitted.remove(id) }
  }
}

struct WatchOrder: View {
  let client: PlaybackClient
  let clip: Clip
  var fetchCandidates: (PlaybackClient, String) async throws -> [WatchCandidate] = { client, id in
    try await WatchCandidate.fetch(client, item: id)
  }
  @State private var selection = WatchSelection()
  @State private var failed = false
  @State private var loading = true
  @State private var revision = 0
  @State private var savedID = ""
  private var store: ShelfStore { ShelfStore.shared(client) }
  var body: some View {
    Group {
      #if os(macOS)
        desktop.mediaPage().navigationTitle("观看顺序")
      #else
        phone
      #endif
    }
    .onChange(of: selection) { savedID = "" }
    .task(id: revision) { await load() }
  }
  #if os(macOS)
    @ViewBuilder private var desktop: some View {
      if loading {
        ProgressView("正在读取观看顺序")
      } else if failed {
        ContentUnavailableView {
          Label("无法载入观看顺序", systemImage: "exclamationmark.triangle")
        } actions: {
          Button("重试") { revision += 1 }
        }
      } else if let first = selection.rows.first {
        let playlist = selection.playlist
        let single = selection.rows.count == 1
        VStack(alignment: .leading, spacing: 0) {
          HStack(spacing: 24) {
            PosterCover(client: client, clip: clip).frame(width: single ? 152 : 100)
            VStack(alignment: .leading, spacing: 12) {
              Text(single ? first.rowTitle : (clip.series.isEmpty ? clip.title : clip.series))
                .font(.title.bold()).lineLimit(2)
              if single {
                Text(
                  [first.relation, first.air ?? "", clip.shelfQuality].filter { !$0.isEmpty }
                    .joined(separator: " · ")
                )
                .foregroundStyle(.secondary)
              }
              VStack(alignment: .leading, spacing: 6) {
                Text("播放列表名称").foregroundStyle(.secondary)
                TextField("播放列表名称", text: $selection.title)
                  .textFieldStyle(.plain).padding(10)
                  .background(.primary.opacity(0.06), in: .rect(cornerRadius: 8))
              }
              HStack(spacing: 12) {
                if !savedID.isEmpty {
                  NavigationLink("打开播放列表") { PlaylistView(store: store, id: savedID) }
                    .buttonStyle(.borderedProminent)
                } else {
                  saveButton(playlist)
                }
                if !single {
                  Text("已选 \(playlist.items.count) / \(selection.rows.count)").foregroundStyle(
                    .secondary
                  ).monospacedDigit()
                }
              }.controlSize(.large)
            }
          }.padding(22).background(.primary.opacity(0.04), in: .rect(cornerRadius: 18))
          if !store.message.isEmpty {
            Text(store.message).foregroundStyle(.secondary).padding(.top, 8)
          }
          if single {
            Text("仅找到这一项。创建后可在播放列表中添加更多影片。")
              .foregroundStyle(.secondary).padding(.top, 16)
          } else {
            HStack(spacing: 14) {
              Text("播放顺序").font(.title3.bold())
              sortActions
              Spacer()
              Button(selection.allSelected ? "取消全选" : "全选") { selection.toggleAll() }
                .buttonStyle(.borderless)
            }.padding(.top, 22).padding(.bottom, 12)
            if selection.ordering == .story {
              Text("根据前传、季集编号和续作标记估算，可拖动调整。").foregroundStyle(.secondary).padding(.bottom, 10)
            }
            HStack(spacing: 18) {
              if selection.rows.contains(where: { $0.special }) {
                Toggle("跳过特别篇、OVA 和 OAD", isOn: $selection.skipSpecials)
              }
              if selection.rows.contains(where: { $0.relation == "总集篇" }) {
                Toggle("跳过总集篇", isOn: $selection.skipRecaps)
              }
            }.toggleStyle(.switch).controlSize(.small)
            if selection.rows.count > 5000 { Text("最多选择 5000 项，仅显示前 5001 项。") }
            Divider()
            List {
              ForEach(selection.rows) { row in
                desktopRow(row)
              }.onMove { selection.move($0, to: $1) }
            }.listStyle(.plain).scrollContentBackground(.hidden)
          }
        }
        .frame(maxWidth: single ? 680 : 860)
        .padding(.horizontal, 30).padding(.vertical, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: single ? .center : .top)
      } else {
        ContentUnavailableView("暂无可播放的影片", systemImage: "film")
      }
    }

    private func desktopRow(_ row: WatchCandidate) -> some View {
      let included = selection.includes(row)
      return HStack(spacing: 14) {
        Button {
          selection.toggle(row.id)
        } label: {
          HStack(spacing: 14) {
            Image(systemName: included ? "checkmark.circle.fill" : "circle")
              .font(.title2).foregroundStyle(
                included ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
            VStack(alignment: .leading, spacing: 5) {
              Text(row.rowTitle).font(.body.weight(.medium)).lineLimit(2)
              Text([row.relation, row.air ?? ""].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer()
          }.contentShape(Rectangle())
        }.buttonStyle(.plain).disabled(selection.skipped(row)).help(row.filename)
          .accessibilityValue(included ? "已选择" : "未选择")
        Menu {
          Button("上移", systemImage: "arrow.up") { selection.shift(row.id, by: -1) }
            .disabled(selection.rows.first?.id == row.id)
          Button("下移", systemImage: "arrow.down") { selection.shift(row.id, by: 1) }
            .disabled(selection.rows.last?.id == row.id)
        } label: {
          Image(systemName: "ellipsis").frame(width: 28, height: 26)
        }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("调整顺序")
        Image(systemName: "line.3.horizontal").foregroundStyle(.secondary).help("拖动排序")
      }.padding(.vertical, 10)
    }
  #endif

  #if os(iOS)
    private var phone: some View {
      List {
        if loading {
          ProgressView()
        } else if failed {
          Button("加载失败，重试") { revision += 1 }
        } else if selection.rows.isEmpty {
          Text("没有可播放的分集")
        } else {
          let playlist = selection.playlist
          VStack(alignment: .leading, spacing: 14) {
            Text("勾选要加入的分集，拖动调整播放顺序。保存后可在「播放列表」中连播，不影响原剧集顺序。")
              .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            TextField("播放列表名称", text: $selection.title).textFieldStyle(.roundedBorder)
            ViewThatFits(in: .horizontal) {
              HStack(spacing: 20) {
                sortActions
                Spacer()
                saveButton(playlist)
              }
              VStack(alignment: .leading, spacing: 12) {
                sortActions
                saveButton(playlist)
              }
            }
            if selection.ordering == .story {
              Text("按前传、季集编号和续作标记估算，请核对后保存。").font(.caption).foregroundStyle(.secondary)
            }
            if selection.rows.contains(where: { $0.special }) {
              Toggle("不加入特别篇、OVA 和 OAD", isOn: $selection.skipSpecials)
            }
            if selection.rows.contains(where: { $0.relation == "总集篇" }) {
              Toggle("不加入总集篇", isOn: $selection.skipRecaps)
            }
            if !savedID.isEmpty {
              NavigationLink("打开播放列表") { PlaylistView(store: store, id: savedID) }
            }
            if !store.message.isEmpty { Text(store.message) }
          }.padding(.vertical, 14).listRowSeparator(.hidden)
          if selection.rows.count > 5000 { Text("候选超过片单上限，请排除部分条目。仅显示前 5001 项。") }
          ForEach(selection.rows) { row in
            let excluded =
              (selection.skipSpecials && row.special)
              || (selection.skipRecaps && row.relation == "总集篇")
            let included = !excluded && !selection.omitted.contains(row.id)
            Button {
              selection.toggle(row.id)
            } label: {
              HStack(spacing: 12) {
                Image(systemName: included ? "checkmark.circle.fill" : "circle")
                  .foregroundStyle(included ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                  .font(.title3)
                VStack(alignment: .leading, spacing: 4) {
                  Text(row.rowTitle).foregroundStyle(.primary).lineLimit(2)
                  Text(
                    [row.relation, row.air ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
                  )
                  .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Image(systemName: "line.3.horizontal").foregroundStyle(.tertiary)
                  .accessibilityHidden(
                    true)
              }.padding(.vertical, 8).contentShape(Rectangle())
            }.buttonStyle(.plain).disabled(excluded).help(row.filename)
              .accessibilityValue(included ? "已选择" : "未选择")
          }.onMove { source, destination in
            selection.move(source, to: destination)
          }
        }
      }.navigationTitle("按顺序创建播放列表")
        .toolbar {
          #if os(iOS)
            EditButton()
          #endif
        }
    }
  #endif

  private var sortActions: some View {
    Menu {
      Button("按播出时间") { selection.sortRows(by: .air) }
      Button("按剧情顺序") { selection.sortRows(by: .story) }
    } label: {
      Label("排序", systemImage: "arrow.up.arrow.down")
    }.fixedSize()
  }

  private func saveButton(_ playlist: Playlist) -> some View {
    #if os(iOS)
      let label = "创建播放列表（\(playlist.items.count) 项）"
    #else
      let label = "创建播放列表"
    #endif
    return Button(label, systemImage: "text.badge.plus") {
      savedID = playlist.id
      store.enqueue(
        .with {
          $0.action = "save"
          $0.playlist = playlist
        })
      Task { await store.sync() }
    }.buttonStyle(.borderedProminent).disabled(!playlist.valid || playlist.items.isEmpty)
  }

}

extension WatchOrder {
  private func load() async {
    loading = true
    defer { loading = false }
    do {
      selection.rows = try await fetchCandidates(client, clip.id)
      let name = clip.series.isEmpty ? clip.title : clip.series
      selection.title = name + (selection.rows.count > 1 ? " · 观看顺序" : "")
      failed = false
      selection.sortRows(by: .air)
    } catch { failed = true }
  }
}
