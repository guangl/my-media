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

struct WatchSelection {
  var rows: [WatchCandidate] = []
  var omitted = Set<String>()
  var skipSpecials = false
  var skipRecaps = false
  var ordering = "播出时间"
  var title = ""
  var playlist: Playlist {
    var list = Playlist.new(
      rows.filter {
        !omitted.contains($0.id) && !(skipSpecials && $0.special)
          && !(skipRecaps && $0.relation == "总集篇")
      }.map(\.id))
    list.title = title
    return list
  }

  mutating func sortRows() {
    guard ordering != "自定义" else { return }
    let byAir = ordering == "播出时间"
    rows.sort { WatchCandidate.precedes($0, $1, byAir: byAir) }
  }

  mutating func move(_ source: IndexSet, to destination: Int) {
    rows.move(fromOffsets: source, toOffset: destination)
    ordering = "自定义"
  }

  mutating func toggle(_ id: String) {
    if !omitted.insert(id).inserted { omitted.remove(id) }
  }
}

struct WatchOrder: View {
  let client: PlaybackClient
  let clip: Clip
  @State private var selection = WatchSelection()
  @State private var failed = false
  @State private var loading = true
  @State private var revision = 0
  @State private var savedID = ""
  private var store: ShelfStore { ShelfStore.shared(client) }
  var body: some View {
    List {
      if loading {
        ProgressView()
      } else if failed {
        Button("加载失败，重试") { revision += 1 }
      } else if selection.rows.isEmpty {
        Text("没有可播放的分集")
      } else {
        Section {
          Picker("排序方式", selection: $selection.ordering) {
            ForEach(["播出时间", "剧情顺序", "自定义"], id: \.self) { Text($0).tag($0) }
          }
          Toggle("跳过特别篇、OVA 和 OAD", isOn: $selection.skipSpecials)
          Toggle("跳过总集篇", isOn: $selection.skipRecaps)
          TextField("片单名称", text: $selection.title)
          let playlist = selection.playlist
          Button("保存为新片单（\(playlist.items.count) 项）") {
            savedID = playlist.id
            Task { await store.change("save", list: playlist) }
          }.disabled(!playlist.valid || playlist.items.isEmpty)
          if !savedID.isEmpty {
            NavigationLink("打开片单并连续播放") { PlaylistView(store: store, id: savedID) }
          }
          if !store.message.isEmpty { Text(store.message) }
        } footer: {
          Text("从本机片库所在服务器按片名和来源编号查找候选。剧情顺序根据前传、季集编号和续作标记估算。请核对候选，点选排除或拖动调整。未标日期的条目排在播出时间末尾。")
        }
        if selection.rows.count > 5000 { Text("候选超过片单上限，请排除部分条目。仅显示前 5001 项。") }
        ForEach(selection.rows) { row in
          let excluded =
            (selection.skipSpecials && row.special)
            || (selection.skipRecaps && row.relation == "总集篇")
          Button {
            selection.toggle(row.id)
          } label: {
            Label {
              VStack(alignment: .leading) {
                Text(row.display)
                Text(
                  [row.relation, row.air ?? "", row.filename].filter { !$0.isEmpty }.joined(
                    separator: " · ")
                ).font(.caption)
              }
            } icon: {
              Image(
                systemName: excluded || selection.omitted.contains(row.id)
                  ? "circle" : "checkmark.circle.fill")
            }
          }.disabled(excluded)
        }.onMove { source, destination in
          selection.move(source, to: destination)
        }
      }
    }.navigationTitle("观看顺序")
      .toolbar {
        #if os(iOS)
          EditButton()
        #endif
      }
      .onChange(of: selection.ordering) { selection.sortRows() }
      .task(id: revision) { await load() }
  }

  private func load() async {
    loading = true
    defer { loading = false }
    do {
      selection.rows = try await WatchCandidate.fetch(client, item: clip.id)
      selection.title = (clip.series.isEmpty ? clip.title : clip.series) + " · 观看顺序"
      failed = false
      selection.sortRows()
    } catch { failed = true }
  }
}
