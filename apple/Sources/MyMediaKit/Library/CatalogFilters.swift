import Foundation
import MyMediaUI
import SwiftUI

struct CatalogRules: Codable, Hashable {
  var values: [String: String] = [:]
  var order = ""
  var state = ""

  subscript(key: String) -> String {
    get { values[key] ?? "" }
    set { values[key] = newValue.isEmpty ? nil : newValue }
  }

  static let fields = [
    ("pinyin", "片名拼音"), ("original", "原名"), ("release", "上映时间"),
    ("added", "入库时间"), ("updated", "更新时间"), ("rating", "评分"), ("votes", "评分人数"),
    ("last_watch", "上次观看"), ("plays", "播放次数"), ("size", "文件大小"), ("duration", "时长"),
    ("path", "文件路径"),
  ]

  var sortField: String {
    get {
      guard let split = order.lastIndex(of: "_") else { return order }
      return String(order[..<split])
    }
    set {
      if newValue.isEmpty || newValue == "random" {
        order = newValue
      } else {
        order = newValue + (["pinyin", "original", "path"].contains(newValue) ? "_asc" : "_desc")
      }
    }
  }

  var ascending: Bool {
    get { order.hasSuffix("_asc") }
    set {
      guard !order.isEmpty && order != "random" else { return }
      order = sortField + (newValue ? "_asc" : "_desc")
    }
  }

  var valid: Bool {
    let low = Double(values["minRating"] ?? "0") ?? -1
    let high = Double(values["maxRating"] ?? "10") ?? -1
    return (0...10).contains(low) && (0...10).contains(high) && low <= high
      && ["year", "decade"].allSatisfy { key in
        self[key].isEmpty
          || (self[key].utf8.count == 4
            && self[key].utf8.allSatisfy { (48...57).contains($0) }
            && (key != "decade" || self[key].hasSuffix("0")))
      }
      && values.values.allSatisfy {
        !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
          && $0.utf8.count <= 256 && !$0.contains("\0")
      }
  }
}

struct LibraryLists: Codable, Equatable {
  var current = CatalogRules()
  var saved: [String: CatalogRules] = [:]

  mutating func select(_ title: String) -> Bool {
    guard let rules = saved[title] else { return false }
    current = rules
    return true
  }

  mutating func apply(_ rules: CatalogRules, title: String) -> Bool {
    guard rules.valid, saved[title] == nil else { return false }
    current = rules
    if !title.isEmpty { saved[title] = rules }
    return true
  }

  static func key(_ address: String, _ library: String) -> String {
    "MyMedia.filters." + address + "/" + library
  }

  static func read(
    _ key: String, from storage: UserDefaults = .standard
  ) -> Self {
    guard let data = storage.data(forKey: key),
      let lists = try? JSONDecoder().decode(Self.self, from: data)
    else { return Self() }
    return lists
  }

  func write(_ key: String, to storage: UserDefaults = .standard) {
    if let data = try? JSONEncoder().encode(self) { storage.set(data, forKey: key) }
  }
}

enum FilterPanel: Hashable {
  case viewing, tracks, metadata

  init(_ rules: CatalogRules) {
    let keys = Set(rules.values.keys)
    if !rules.valid {
      self = .metadata
    } else if !keys.isDisjoint(with: [
      "resolution", "versions", "hdr", "mandarin", "sidecar", "video", "audio",
    ]) {
      self = .tracks
    } else if keys.isSubset(of: ["watch", "favorite", "status", "provider", "gaps", "chinese"]) {
      self = .viewing
    } else {
      self = .metadata
    }
  }
}

struct CatalogFilters: View {
  @Binding var lists: LibraryLists
  let searching: Bool
  @Environment(\.dismiss) private var dismiss
  @State private var draft: CatalogRules
  @State private var name = ""
  @State private var panel: FilterPanel
  @State private var editingList: String?
  @State private var confirmingUpdate = false

  init(lists: Binding<LibraryLists>, searching: Bool = false) {
    self.searching = searching
    _lists = lists
    _draft = State(initialValue: lists.wrappedValue.current)
    _panel = State(initialValue: FilterPanel(lists.wrappedValue.current))
  }

  var body: some View {
    NavigationStack {
      Form {
        if let editingList, let saved = lists.saved[editingList] {
          Section("编辑智能列表") {
            Text(editingList).font(.headline)
            Text(saved.smartListSummary).font(.caption).foregroundStyle(.secondary)
          }
        } else if !searching && !lists.saved.isEmpty {
          smartLists
        }
        MediaChoiceGroup(
          "条件分组", selection: $panel,
          options: [
            (.viewing, searching ? "观看" : "排序与观看"), (.tracks, "版本与音视频"), (.metadata, "作品资料"),
          ])
        switch panel {
        case .viewing: viewing
        case .tracks: tracks
        case .metadata: metadata
        }
        if !draft.valid && panel != .metadata {
          MediaNotice("请检查评分、年份及输入长度，筛选条件不能只填空格。", .error)
        }
        if !searching && editingList == nil {
          Section("保存当前条件为智能列表") {
            TextField("列表名称（可选）", text: $name).mediaField()
            Text("只保存本库的筛选条件。每次打开时重新查询，搜索词不会保存。")
              .font(.caption)
            if lists.saved[title] != nil { MediaNotice("名称已存在，请换一个名称。", .warning) }
          }
        }
      }.formStyle(.grouped)
        .navigationTitle(searching ? "筛选搜索结果" : "筛选与排序")
        .toolbar {
          ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
          ToolbarItem(placement: .confirmationAction) {
            if let editingList, let saved = lists.saved[editingList] {
              Button("更新") { confirmingUpdate = true }
                .disabled(!draft.valid || draft == saved)
                .confirmationDialog(
                  "更新智能列表“\(editingList)”？", isPresented: $confirmingUpdate,
                  titleVisibility: .visible
                ) {
                  Button("更新并应用") {
                    if lists.replace(editingList, matching: saved, with: draft) { dismiss() }
                  }
                  Button("取消", role: .cancel) {}
                } message: {
                  Text("已保存\n\(saved.smartListSummary)\n\n更新后\n\(draft.smartListSummary)")
                }
            } else {
              Button(title.isEmpty ? "应用" : "保存并应用") {
                if lists.apply(draft, title: title) { dismiss() }
              }.disabled(!draft.valid || lists.saved[title] != nil)
            }
          }
        }
    }
    #if os(macOS)
      .mediaPanelSize(460, 560)
    #endif
  }

  private var title: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

  private var smartLists: some View {
    Section("智能列表") {
      ForEach(lists.saved.keys.sorted(), id: \.self) { key in
        if let rules = lists.saved[key] {
          SmartListRow(
            title: key, rules: rules, lists: $lists,
            edit: {
              editingList = key
              draft = rules
              panel = FilterPanel(rules)
            }, finish: { dismiss() })
        }
      }
    }
  }

  private func filterRow(_ facet: CatalogFacet) -> some View {
    let options = [MediaOption("", "全部")] + facet.options.map { MediaOption($0.0, $0.1) }
    return MediaSettingRow(facet.title) {
      MediaFilterChips(facet.title, selection: $draft[facet.id], options: options)
    }
  }

  private var viewing: some View {
    Section {
      Button("重置全部条件") { draft = CatalogRules() }.buttonStyle(MediaButtonStyle(.inline))
      if !searching {
        Picker("排序", selection: $draft.sortField) {
          #if os(iOS)
            Text("默认（按名称）").tag("")
          #else
            Text("默认 / 搜索相关度").tag("")
          #endif
          ForEach(CatalogRules.fields, id: \.0) { option in
            Text(option.1).tag(option.0)
          }
          Text("随机").tag("random")
        }
        if !draft.order.isEmpty && draft.order != "random" {
          MediaSettingRow("顺序") {
            MediaChoiceGroup(
              "顺序", selection: $draft.ascending, options: [(true, "升序"), (false, "降序")])
          }
        }
      }
      ForEach(CatalogFacet.viewing) { facet in filterRow(facet) }
    }
  }

  private var tracks: some View {
    Section("版本与音视频") {
      filterRow(CatalogFacet.resolution)
      ForEach(CatalogFacet.versions, id: \.0) { option in
        MediaSettingRow(option.1) {
          MediaChoiceGroup(
            option.1, selection: $draft[option.0], options: [("", "不限"), ("yes", "有"), ("no", "无")])
        }
      }
      TextField("视频编码，如 hevc", text: $draft["video"]).mediaField()
      TextField("音频编码，如 aac", text: $draft["audio"]).mediaField()
      Text("按扫描时读取的轨道标签筛选。信息不明的文件仅在“不限”中显示。").font(.caption).foregroundStyle(.secondary)
    }
  }

  private var metadata: some View {
    Section("资料条件") {
      TextField("最低评分（0–10）", text: $draft["minRating"]).mediaField()
      TextField("最高评分（0–10）", text: $draft["maxRating"]).mediaField()
      TextField("年份，如 2025", text: $draft["year"]).mediaField()
      TextField("年代，如 2020", text: $draft["decade"]).mediaField()
      if !draft.valid { MediaNotice("请检查评分、四位年份、年代及输入长度，筛选条件不能只填空格。", .error) }
      TextField("国家或地区", text: $draft["country"]).mediaField()
      TextField("原始语言，如 zh", text: $draft["language"]).mediaField()
      TextField("类型", text: $draft["genres"]).mediaField()
      TextField("标签", text: $draft["tags"]).mediaField()
      TextField("发行公司", text: $draft["distributors"]).mediaField()
      TextField("制作公司", text: $draft["companies"]).mediaField()
      TextField("演员", text: $draft["actors"]).mediaField()
      TextField("导演", text: $draft["directors"]).mediaField()
      TextField("声优", text: $draft["voices"]).mediaField()
      TextField("技术信息包含", text: $draft["technical"]).mediaField()
    }
  }
}

#if os(macOS)
  struct CatalogSelection: View {
    @Binding var rules: CatalogRules
    let sortedByGroup: Bool
    let shuffle: () -> Void

    var body: some View {
      HStack(spacing: 8) {
        if !sortedByGroup {
          if rules.order == "random" {
            Button("重新随机排列", systemImage: "shuffle", action: shuffle).help("重新随机排列")
          } else if let title = CatalogRules.fields.first(where: { $0.0 == rules.sortField })?.1 {
            Button(title, systemImage: rules.ascending ? "arrow.up" : "arrow.down") {
              rules.ascending.toggle()
            }.help("反转排序方向")
          }
        }
        if !rules.values.isEmpty {
          Text("\(rules.values.count) 项筛选").foregroundStyle(.secondary)
        }
        Button("清除筛选和排序", systemImage: "xmark.circle.fill") {
          rules = CatalogRules()
        }.labelStyle(.iconOnly).help("清除筛选和排序")
      }.buttonStyle(MediaButtonStyle(.inline)).labelStyle(.titleAndIcon).fixedSize()
    }
  }
#endif
