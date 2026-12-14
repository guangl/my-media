import SwiftUI

enum HomeSection: String, Codable, CaseIterable {
  case featured = "轮播"
  case continuing = "继续观看"
  case next = "接下来观看"
  case pinned = "固定片单"
  case today = "今日播出"
  case following = "追番更新"
  case recent = "最近添加"
  case updated = "最近更新"
  case favorites = "我的收藏"
  case smart = "智能列表"
  case libraries = "媒体库"
}

struct HomeRow: Identifiable, Codable, Equatable {
  var id: HomeSection
  var title: String
  var enabled = true
  var limit = 12
  var grid = false
  var featuredList: String?
  static func restore(_ bytes: Data) -> [HomeRow] {
    guard let saved = try? JSONDecoder().decode([HomeRow].self, from: bytes),
      Set(saved.map(\.id)).count == saved.count
    else { return standard }
    return saved + standard.filter { row in !saved.contains { $0.id == row.id } }
  }
  init(_ section: HomeSection) {
    id = section
    title = section.rawValue
    if section == .featured { limit = 5 }
  }
  static let standard = HomeSection.allCases.map { HomeRow($0) }
  func items(_ data: ShelfData) -> [String] {
    let ids: [String]
    switch id {
    case .featured:
      ids = data.playlists.first { $0.id == featuredList }?.items ?? data.updated
    case .following: ids = data.following
    case .continuing: ids = data.continuing
    case .next: ids = data.nextUp
    case .recent: ids = data.recent
    case .updated: ids = data.updated
    case .today: ids = data.today
    default: return []
    }
    return Array(ids.prefix(max(0, limit)))
  }
}

struct HomeLayout: View {
  @Binding var rows: [HomeRow]
  var playlists: [Playlist] = []
  @Environment(\.dismiss) private var dismiss
  var body: some View {
    NavigationStack {
      List {
        ForEach($rows) { $row in
          DisclosureGroup {
            Toggle("显示", isOn: $row.enabled)
            TextField("名称", text: $row.title)
            Stepper("显示 \(row.limit) 项", value: $row.limit, in: 1...50)
            if row.id == .featured {
              Picker("轮播来源", selection: $row.featuredList) {
                Text("最近更新").tag(nil as String?)
                ForEach(playlists, id: \.id) { list in Text(list.title).tag(Optional(list.id)) }
              }
            }
            if [.following, .continuing, .next, .recent, .updated, .today].contains(row.id) {
              Toggle("网格布局", isOn: $row.grid)
            }
          } label: {
            Text(row.id.rawValue)
          }
        }.onMove { source, destination in rows.move(fromOffsets: source, toOffset: destination) }
        Button("恢复默认") { rows = HomeRow.standard }
      }.navigationTitle("本机首页")
        .toolbar {
          #if os(iOS)
            EditButton()
          #endif
          Button("完成") { dismiss() }
        }
    }.frame(minWidth: 300, minHeight: 380)
  }
}

struct HomeCards: View {
  let row: HomeRow
  let store: ShelfStore
  let items: [Clip]
  @State private var current = 0
  var body: some View {
    if row.id == .featured, !items.isEmpty {
      let item = items[current % items.count]
      VStack {
        NavigationLink {
          ClipDetail(client: store.client, library: item.libraryID, clip: item)
        } label: {
          VStack {
            Thumbnail(client: store.client, clip: item, width: 960).frame(height: 210)
            Text(item.display).font(.headline)
          }
        }.buttonStyle(.plain)
        if items.count > 1 {
          HStack {
            Button("上一张", systemImage: "chevron.left") {
              current = (current + items.count - 1) % items.count
            }
            Text("\(current % items.count + 1) / \(items.count)")
            Button("下一张", systemImage: "chevron.right") { current = (current + 1) % items.count }
          }.buttonStyle(.borderless).labelStyle(.iconOnly)
        }
      }.task(id: items.count) {
        while !Task.isCancelled && items.count > 1 {
          do { try await Task.sleep(for: .seconds(8)) } catch { return }
          current = (current + 1) % items.count
        }
      }
    } else if row.grid {
      LazyVGrid(columns: [GridItem(.adaptive(minimum: 135))], spacing: 12) { cards }
    } else {
      ScrollView(.horizontal) { LazyHStack(alignment: .top, spacing: 14) { cards } }
    }
  }

  private var cards: some View {
    ForEach(items, id: \.id) { clip in
      NavigationLink {
        ClipDetail(client: store.client, library: clip.libraryID, clip: clip)
      } label: {
        VStack(alignment: .leading) {
          Thumbnail(client: store.client, clip: clip).frame(width: 135, height: 145)
          Text(clip.display).lineLimit(2)
          ClipProgress(item: clip)
        }.frame(width: 135, alignment: .leading)
      }.buttonStyle(.plain)
        .contextMenu {
          if row.id == .continuing {
            Button("移出继续观看，保留历史") { Task { await store.change("dismiss", item: clip.id) } }
          }
        }
    }
  }
}
