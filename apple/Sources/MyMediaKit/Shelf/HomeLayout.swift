import SwiftUI

enum HomeSection: String, Codable, CaseIterable {
  case featured = "轮播"
  case continuing = "继续观看"
  case recent = "最近入库"
  case next = "接下来观看"
  case pinned = "固定片单"
  case today = "今日播出"
  case favorites = "我的收藏"
  case smart = "智能列表"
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
    case .smart: "line.3.horizontal.decrease"
    case .libraryCards, .legacyLibraries: "books.vertical"
    }
  }

  var isLegacy: Bool {
    [.legacyLibraries, .legacyAdded, .legacyFollowing, .legacyUpdated].contains(self)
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

  static func restore(_ bytes: Data) -> [HomeRow] {
    guard let saved = try? JSONDecoder().decode([HomeRow].self, from: bytes),
      Set(saved.map(\.id)).count == saved.count
    else { return standard }
    var rows: [HomeRow] = []
    for var row in saved where row.id != .featured && row.id != .legacyLibraries {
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
    case .recent: ids = data.recent
    case .today: ids = data.today
    default: return []
    }
    return expanded ? ids : Array(ids.prefix(max(0, limit)))
  }

  func visible(
    _ data: ShelfData, clips: [String: Clip], expanded: Bool = false,
    excluding featuredID: String = ""
  ) -> [Clip] {
    let session = clips[featuredID]?.progress.session ?? ""
    return items(data, expanded: expanded).compactMap { clips[$0] }.filter {
      guard id == .continuing, !featuredID.isEmpty else { return true }
      return $0.id != featuredID && (session.isEmpty || session != $0.progress.session)
    }
  }

  var hasLimit: Bool {
    if id == .libraryCards { return false }
    return id != .smart
  }

  func startsPlayback(_ clip: Clip) -> Bool {
    clip.playable && (id == .continuing || id == .next)
  }

  var exactEpisode: Bool {
    [.today, .recent, .next, .continuing].contains(id)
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
            }.onMove { source, destination in rows.move(fromOffsets: source, toOffset: destination)
            }
          } header: {
            Text("显示项目")
          } footer: {
            Text("点“排序”后拖动栏目。没有内容的栏目会自动隐藏。")
          }
          Section {
            NavigationLink("栏目选项") {
              List {
                ForEach($rows) { $row in
                  DisclosureGroup(row.title.isEmpty ? row.id.rawValue : row.title) {
                    options($row)
                  }
                }
              }.navigationTitle("栏目选项")
            }
            Button("恢复默认") { rows = HomeRow.standard }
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
          Text("编辑首页").font(.title2.bold())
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
                  .toggleStyle(.switch).controlSize(.small)
              }.frame(minHeight: 34).contentShape(Rectangle()).tag(row.id)
            }.onMove { rows.move(fromOffsets: $0, toOffset: $1) }
          }.listStyle(.inset).scrollContentBackground(.hidden).frame(width: 304)
          Divider()
          VStack(alignment: .leading, spacing: 18) {
            if let index = rows.firstIndex(where: { $0.id == configuring }) {
              let row = rows[index]
              Label(HomeRow(row.id).title, systemImage: row.id.symbol).font(.headline)
              VStack(alignment: .leading, spacing: 8) {
                Text("栏目名称").foregroundStyle(.secondary)
                TextField(HomeRow(row.id).title, text: $rows[index].title).textFieldStyle(
                  .roundedBorder)
              }
              if row.hasLimit {
                SettingAmount("显示数量", $rows[index].limit, 1...50, "项", [6, 12, 18, 24, 36, 50])
              }
              if [.continuing, .next, .recent, .today].contains(row.id) {
                Picker("排列方式", selection: $rows[index].grid) {
                  Text("横向滚动").tag(false)
                  Text("网格").tag(true)
                }.pickerStyle(.segmented)
              }
              Divider()
              HStack {
                Button("上移", systemImage: "arrow.up") { rows.swapAt(index, index - 1) }.disabled(
                  index == 0)
                Button("下移", systemImage: "arrow.down") { rows.swapAt(index, index + 1) }
                  .disabled(index + 1 >= rows.count)
              }
              Spacer()
              Text("拖动左侧栏目可调整顺序。没有内容的栏目会自动隐藏。").font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            } else {
              Text("在左侧选择要编辑的栏目").foregroundStyle(.secondary)
            }
          }.id(configuring).transition(.opacity).padding(22).frame(
            maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }.animation(.smooth(duration: 0.22), value: configuring)
          .animation(.smooth(duration: 0.25), value: rows.map(\.id))
        Divider()
        HStack {
          Button("恢复默认") { rows = HomeRow.standard }.disabled(rows == HomeRow.standard)
          Spacer()
          Button("完成") { dismiss() }.keyboardShortcut(.defaultAction).buttonStyle(
            .borderedProminent)
        }.padding(.horizontal, 20).padding(.vertical, 14)
      }.frame(width: 666, height: 510).mediaPanelTheme().presentationSizing(.fitted)
    #endif
  }

  #if os(macOS)
    @State private var configuring: HomeSection? = .continuing
  #endif

  @ViewBuilder private func options(_ binding: Binding<HomeRow>) -> some View {
    let row = binding.wrappedValue
    TextField("名称", text: binding.title)
    if row.hasLimit {
      Stepper("显示 \(row.limit) 项", value: binding.limit, in: 1...50)
    }
    if [.continuing, .next, .recent, .today].contains(row.id) {
      Toggle("网格布局", isOn: binding.grid)
    }
  }
}
