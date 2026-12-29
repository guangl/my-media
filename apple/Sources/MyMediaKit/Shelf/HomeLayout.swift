import MyMediaUI
import SwiftUI

enum HomeSection: String, Codable, CaseIterable {
  case featured = "轮播"
  case continuing = "继续观看"
  case recent = "最近入库"
  case next = "接下来观看"
  case pinned = "固定片单"
  case today = "今日播出"
  case favorites = "我的收藏"
  case unwatched = "未观看"
  case legacySmart = "智能列表"
  case libraryCards = "媒体库卡片"
  case legacyLibraries = "媒体库"

  // Decode layouts saved before the three update shelves were combined.
  case legacyAdded = "最近添加"
  case legacyFollowing = "追番更新"
  case legacyUpdated = "最近更新"

  var symbol: String {
    switch self {
    case .featured: "rectangle.stack"
    case .continuing: "play.circle"
    case .recent, .legacyAdded, .legacyUpdated: "clock"
    case .next: "forward.end"
    case .pinned: "list.bullet.rectangle"
    case .today, .legacyFollowing: "calendar"
    case .favorites: "heart"
    case .unwatched, .legacySmart: "eye.slash"
    case .libraryCards, .legacyLibraries: "books.vertical"
    }
  }

  var isLegacy: Bool {
    [.legacySmart, .legacyLibraries, .legacyAdded, .legacyFollowing, .legacyUpdated].contains(self)
  }
}

struct HomeRow: Identifiable, Codable, Equatable {
  var id: HomeSection
  var title: String
  var enabled = true
  var limit = 12
  var grid = false
  // Only editable shelves are persisted. Older layouts may include a movable banner.
  static func displayed(_ rows: [HomeRow]) -> [HomeRow] {
    [HomeRow(.featured)] + rows.filter { $0.id != .featured && $0.enabled }
  }

  static func clipIDs(_ rows: [HomeRow], data: ShelfData) -> [String] {
    let enabled = displayed(rows)
    var ids = enabled.flatMap { $0.items(data) }
    if let favorites = enabled.first(where: { $0.id == .favorites }) {
      ids += data.visibleFavorites.prefix(favorites.limit).filter { $0.kind == "work" }.map(
        \.itemID)
    }
    var seen = Set<String>()
    return ids.filter { seen.insert($0).inserted }
  }

  static func restore(_ bytes: Data) -> [HomeRow] {
    guard let saved = try? JSONDecoder().decode([HomeRow].self, from: bytes),
      Set(saved.map(\.id)).count == saved.count
    else { return standard }
    var rows: [HomeRow] = []
    for var row in saved where row.id != .featured && row.id != .legacyLibraries {
      if row.id == .legacySmart {
        row.id = .unwatched
        row.title = row.id.rawValue
      }
      if row.id == .unwatched && rows.contains(where: { $0.id == .unwatched }) { continue }
      if row.id.isLegacy {
        if let index = rows.firstIndex(where: { $0.id == .recent }) {
          if row.enabled { rows[index].enabled = true }
          continue
        }
        if row.title == row.id.rawValue { row.title = HomeSection.recent.rawValue }
        row.id = .recent
      } else if row.id == .recent && rows.contains(where: { $0.id == .recent }) {
        continue
      }
      if row.id == .pinned && row.title == row.id.rawValue { row.title = "播放列表" }
      rows.append(row)
    }
    return rows + standard.filter { row in !rows.contains { $0.id == row.id } }
  }
  init(_ section: HomeSection) {
    id = section
    title = section.rawValue
    if section == .libraryCards { title = "媒体库" }
    if section == .pinned { title = "播放列表" }
    if section == .featured { limit = 5 }
  }
  static let standard = HomeSection.allCases.filter { !$0.isLegacy && $0 != .featured }.map {
    HomeRow($0)
  }
  func items(_ data: ShelfData, expanded: Bool = false) -> [String] {
    let ids: [String]
    switch id {
    case .featured:
      ids = data.updated
    case .continuing: ids = data.continuing
    case .next: ids = data.nextUp
    case .unwatched: ids = data.unwatched
    case .recent: ids = data.recent
    case .today: ids = data.today
    default: return []
    }
    return expanded ? ids : Array(ids.prefix(max(0, limit)))
  }

  func visible(_ data: ShelfData, clips: [String: Clip], expanded: Bool = false) -> [Clip] {
    items(data, expanded: expanded).compactMap { clips[$0] }
  }

  var hasLimit: Bool {
    id != .libraryCards
  }

  func startsPlayback(_ clip: Clip) -> Bool {
    clip.playable && (id == .continuing || id == .next)
  }

  var episodeEntry: EpisodeEntry {
    if id == .recent { return .arrival }
    return [.today, .next, .continuing, .unwatched].contains(id) ? .exact : .work
  }
}

struct HomeLayout: View {
  @Binding var rows: [HomeRow]
  #if os(iOS)
    @State private var orderMode: EditMode = .inactive
  #endif
  @Environment(\.dismiss) private var dismiss
  var body: some View {
    #if os(iOS)
      NavigationStack {
        List {
          Section {
            ForEach($rows) { $row in
              Toggle(row.title.isEmpty ? row.id.rawValue : row.title, isOn: $row.enabled)
                .toggleStyle(MediaSwitchStyle())
            }.onMove { source, destination in rows.move(fromOffsets: source, toOffset: destination)
            }
          } header: {
            Text("显示项目")
          } footer: {
            Text("点“排序”后拖动栏目。没有内容的栏目会自动隐藏。")
          }
          Section {
            Button("恢复默认") { rows = HomeRow.standard }.buttonStyle(MediaButtonStyle(.inline))
          }
        }
        .environment(\.editMode, $orderMode)
        .navigationTitle("编辑首页")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("关闭", systemImage: "xmark") { dismiss() }
          }
          ToolbarItem(placement: .primaryAction) {
            Button(orderMode.isEditing ? "完成" : "排序") {
              withAnimation { orderMode = orderMode.isEditing ? .inactive : .active }
            }
          }
        }
      }.frame(minWidth: 300, minHeight: 380)
    #else
      VStack(spacing: 0) {
        HStack {
          MediaHeading("编辑首页")
          Spacer()
          Text("已启用 \(rows.filter(\.enabled).count) / \(rows.count)").foregroundStyle(.secondary)
        }.padding(20)
        Divider()
        HStack(spacing: 0) {
          List(selection: $configuring) {
            ForEach($rows) { $row in
              HStack(spacing: 10) {
                Image(systemName: "line.3.horizontal").foregroundStyle(.secondary)
                Image(systemName: row.id.symbol).frame(width: 20)
                Text(row.title.isEmpty ? HomeRow(row.id).title : row.title).lineLimit(1)
                Spacer()
                Toggle(row.id.rawValue, isOn: $row.enabled).labelsHidden()
                  .toggleStyle(MediaSwitchStyle()).controlSize(.small)
              }.frame(minHeight: 34).contentShape(Rectangle()).tag(row.id)
            }.onMove { rows.move(fromOffsets: $0, toOffset: $1) }
          }.listStyle(.inset).scrollContentBackground(.hidden).frame(
            minWidth: 208, idealWidth: 276, maxWidth: 320)
          Divider()
          ScrollView {
            VStack(alignment: .leading, spacing: 18) {
              if let index = rows.firstIndex(where: { $0.id == configuring }) {
                let row = rows[index]
                Label(HomeRow(row.id).title, systemImage: row.id.symbol).font(.headline)
                VStack(alignment: .leading, spacing: 8) {
                  Text("栏目名称").foregroundStyle(.secondary)
                  TextField(HomeRow(row.id).title, text: $rows[index].title).mediaField()
                }
                if row.hasLimit {
                  SettingAmount("显示数量", $rows[index].limit, 1...50, "项", [6, 12, 18, 24, 36, 50])
                }
                if [.continuing, .next, .recent, .today].contains(row.id) {
                  MediaSettingRow("排列方式") {
                    MediaChoiceGroup(
                      "排列方式", selection: $rows[index].grid,
                      options: [(false, "横向滚动"), (true, "网格")])
                  }
                }
                Divider()
                HStack {
                  Button("上移", systemImage: "arrow.up") { rows.swapAt(index, index - 1) }.disabled(
                    index == 0)
                  Button("下移", systemImage: "arrow.down") { rows.swapAt(index, index + 1) }
                    .disabled(index + 1 >= rows.count)
                }.buttonStyle(MediaButtonStyle())
                Spacer()
                Text("拖动左侧栏目可调整顺序。没有内容的栏目会自动隐藏。").font(.callout).foregroundStyle(.secondary)
                  .fixedSize(horizontal: false, vertical: true)
              } else {
                MediaInlineState("在左侧选择要编辑的栏目", icon: "sidebar.left")
              }
            }.id(configuring).transition(.opacity).padding(22).frame(
              maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
          }.frame(minWidth: 260)
        }.animation(.smooth(duration: 0.22), value: configuring)
          .animation(.smooth(duration: 0.25), value: rows.map(\.id))
        Divider()
        HStack {
          Button("恢复默认") { rows = HomeRow.standard }.buttonStyle(MediaButtonStyle()).disabled(
            rows == HomeRow.standard)
          Spacer()
          Button("完成") { dismiss() }.keyboardShortcut(.defaultAction).buttonStyle(
            MediaButtonStyle(.primary))
        }.padding(.horizontal, 20).padding(.vertical, 14)
      }.mediaPanelSize(666, 510, minimum: 500).mediaPanelTheme()
    #endif
  }

  #if os(macOS)
    @State private var configuring: HomeSection? = .continuing
  #endif
}

extension ShelfHome {
  static func showsEditButton(offset: CGFloat, topInset: CGFloat) -> Bool {
    offset + topInset < 44
  }
}
