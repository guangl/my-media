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
    NavigationStack {
      #if os(iOS)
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
      #else
        VStack(spacing: 0) {
          HStack {
            Text("编辑首页").font(.title2.bold())
            Spacer()
            Button("恢复默认") { rows = HomeRow.standard }.buttonStyle(.borderless)
              .disabled(rows == HomeRow.standard)
            Button("完成") { dismiss() }.keyboardShortcut(.defaultAction)
              .buttonStyle(.borderedProminent).controlSize(.large)
          }.padding(.horizontal, 22).padding(.vertical, 16)
          Divider()
          List {
            ForEach($rows) { $row in
              HStack(spacing: 14) {
                Image(systemName: "line.3.horizontal").foregroundStyle(.tertiary)
                Image(systemName: row.id.symbol).font(.title3).foregroundStyle(.tint).frame(
                  width: 22)
                Text(row.title.isEmpty ? row.id.rawValue : row.title).font(.body.weight(.medium))
                Spacer()
                Button("栏目选项", systemImage: "slider.horizontal.3") { configuring = row.id }
                  .buttonStyle(.plain).labelStyle(.iconOnly).foregroundStyle(.secondary)
                  .help("栏目选项")
                  .popover(
                    isPresented: Binding(
                      get: { configuring == row.id }, set: { if !$0 { configuring = nil } })
                  ) {
                    Form { options($row) }.padding(20).frame(width: 320)
                  }
                Toggle(row.id.rawValue, isOn: $row.enabled).labelsHidden().toggleStyle(.switch)
              }.frame(minHeight: 39).padding(.horizontal, 10)
            }.onMove { source, destination in rows.move(fromOffsets: source, toOffset: destination)
            }
          }.listStyle(.inset).scrollContentBackground(.hidden).padding(.horizontal, 6)
          Text("拖动栏目调整顺序。没有内容的栏目会自动隐藏。")
            .font(.callout).foregroundStyle(.secondary).frame(
              maxWidth: .infinity, alignment: .leading
            )
            .padding(.horizontal, 22).padding(.vertical, 14)
        }.frame(width: 500, height: 550)
      #endif
    }.frame(minWidth: 300, minHeight: 380).mediaPanelTheme()
  }

  #if os(macOS)
    @State private var configuring: HomeSection?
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
