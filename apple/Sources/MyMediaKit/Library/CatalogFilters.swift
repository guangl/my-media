import Foundation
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

  var orderTitle: String {
    if order == "added_desc" { return "最近添加" }
    if order == "random" { return "随机" }
    return Self.fields.first { $0.0 == sortField }?.1 ?? "默认排序"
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
      } && values.values.allSatisfy { $0.utf8.count <= 256 && !$0.contains("\0") }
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
    _ key: String, from storage: UserDefaults = .standard, defaultOrder: String = ""
  ) -> Self {
    guard let data = storage.data(forKey: key),
      let lists = try? JSONDecoder().decode(Self.self, from: data)
    else { return Self(current: CatalogRules(order: defaultOrder)) }
    return lists
  }

  func write(_ key: String, to storage: UserDefaults = .standard) {
    if let data = try? JSONEncoder().encode(self) { storage.set(data, forKey: key) }
  }
}

#if os(macOS)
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
#endif

struct CatalogFilters: View {
  @Binding var lists: LibraryLists
  @Environment(\.dismiss) private var dismiss
  @State private var draft: CatalogRules
  @State private var name = ""
  #if os(macOS)
    @State private var panel: FilterPanel
  #endif

  init(lists: Binding<LibraryLists>) {
    _lists = lists
    _draft = State(initialValue: lists.wrappedValue.current)
    #if os(macOS)
      _panel = State(initialValue: FilterPanel(lists.wrappedValue.current))
    #endif
  }

  var body: some View {
    NavigationStack {
      Form {
        if !lists.saved.isEmpty {
          Section("智能列表") {
            ForEach(lists.saved.keys.sorted(), id: \.self) { key in
              HStack {
                Button(key) {
                  if lists.select(key) { dismiss() }
                }
                Spacer()
                Button("删除", systemImage: "trash", role: .destructive) {
                  lists.saved.removeValue(forKey: key)
                }.labelStyle(.iconOnly)
              }.buttonStyle(.borderless)
            }
          }
        }
        #if os(macOS)
          Picker("条件分组", selection: $panel) {
            Text("排序与观看").tag(FilterPanel.viewing)
            Text("版本与音视频").tag(FilterPanel.tracks)
            Text("作品资料").tag(FilterPanel.metadata)
          }.pickerStyle(.segmented).labelsHidden()
          switch panel {
          case .viewing: viewing
          case .tracks: tracks
          case .metadata: metadata
          }
          if !draft.valid && panel != .metadata {
            Text("请检查作品资料中的评分和年份，或缩短输入内容。").foregroundStyle(.red)
          }
        #else
          viewing
          tracks
          metadata
        #endif
        Section("保存当前条件为智能列表") {
          TextField("列表名称（可选）", text: $name)
          Text("只保存本库的条件和排序。每次打开时重新查询，搜索词不会保存。")
            .font(.caption)
          if lists.saved[title] != nil { Text("名称已存在，请换一个名称。") }
        }
      }.formStyle(.grouped)
        .navigationTitle("筛选与排序")
        .toolbar {
          ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
          ToolbarItem(placement: .confirmationAction) {
            Button(title.isEmpty ? "应用" : "保存并应用") {
              if lists.apply(draft, title: title) { dismiss() }
            }.disabled(!draft.valid || lists.saved[title] != nil)
          }
        }
    }
    #if os(macOS)
      .frame(minWidth: 460, minHeight: 560)
    #endif
  }

  private var title: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

  private var viewing: some View {
    Section {
      Button("重置全部条件") { draft = CatalogRules() }
      #if os(macOS)
        Picker("排序", selection: $draft.sortField) {
          Text("默认 / 搜索相关度").tag("")
          ForEach(CatalogRules.fields, id: \.0) { option in
            Text(option.1).tag(option.0)
          }
          Text("随机").tag("random")
        }
        if !draft.order.isEmpty && draft.order != "random" {
          Picker("顺序", selection: $draft.ascending) {
            Text("升序").tag(true)
            Text("降序").tag(false)
          }.pickerStyle(.segmented)
        }
      #else
        Picker("排序", selection: $draft.order) {
          Text("默认 / 搜索相关度").tag("")
          Text("路径升序").tag("path_asc")
          Text("路径降序").tag("path_desc")
        }
      #endif
      Picker("作品收藏", selection: $draft["favorite"]) {
        Text("全部").tag("")
        Text("已收藏").tag("yes")
        Text("未收藏").tag("no")
      }
      Picker("观看状态", selection: $draft["watch"]) {
        Text("全部").tag("")
        Text("未观看").tag("new")
        Text("观看中").tag("progress")
        Text("已观看").tag("watched")
      }
      Picker("播出状态", selection: $draft["status"]) {
        Text("全部").tag("")
        Text("已完结").tag("ended")
        Text("连载中").tag("ongoing")
      }
      Picker("缺集", selection: $draft["gaps"]) {
        Text("全部").tag("")
        Text("有已播缺集").tag("yes")
        Text("无已知缺集").tag("no")
      }
      Picker("中文字幕", selection: $draft["chinese"]) {
        Text("全部").tag("")
        Text("有中文字幕").tag("yes")
        Text("可切换").tag("track")
        Text("仅硬字幕").tag("hard")
        Text("确认缺中文").tag("no")
        Text("待核实").tag("unknown")
      }
      Picker("资料来源", selection: $draft["provider"]) {
        Text("全部").tag("")
        ForEach(["bangumi", "tmdb", "tvmaze", "wikidata", "local"], id: \.self) {
          Text($0).tag($0)
        }
      }
    }
  }

  private var tracks: some View {
    Section("版本与音视频") {
      Picker("分辨率", selection: $draft["resolution"]) {
        Text("全部").tag("")
        Text("4K 及以上").tag("4k")
        Text("1080p").tag("1080p")
        Text("720p").tag("720p")
        Text("标清").tag("sd")
      }
      ForEach(
        [("versions", "多个画质版本"), ("hdr", "HDR"), ("sidecar", "外挂字幕"), ("mandarin", "普通话音轨")],
        id: \.0
      ) { option in
        Picker(option.1, selection: $draft[option.0]) {
          Text("不限").tag("")
          Text("有").tag("yes")
          Text("无").tag("no")
        }.pickerStyle(.segmented)
      }
      TextField("视频编码，如 hevc", text: $draft["video"])
      TextField("音频编码，如 aac", text: $draft["audio"])
      Text("按扫描时读取的轨道标签筛选。信息不明的文件仅在“不限”中显示。").font(.caption).foregroundStyle(.secondary)
    }
  }

  private var metadata: some View {
    Section("资料条件") {
      TextField("最低评分（0–10）", text: $draft["minRating"])
      TextField("最高评分（0–10）", text: $draft["maxRating"])
      TextField("年份，如 2025", text: $draft["year"])
      TextField("年代，如 2020", text: $draft["decade"])
      if !draft.valid { Text("请检查评分范围、四位年份、年代和输入长度。").foregroundStyle(.red) }
      #if os(macOS)
        TextField("国家或地区", text: $draft["country"])
        TextField("原始语言，如 zh", text: $draft["language"])
      #endif
      TextField("类型", text: $draft["genres"])
      TextField("标签", text: $draft["tags"])
      TextField("发行公司", text: $draft["distributors"])
      TextField("制作公司", text: $draft["companies"])
      TextField("演员", text: $draft["actors"])
      TextField("导演", text: $draft["directors"])
      TextField("声优", text: $draft["voices"])
      TextField("技术信息包含", text: $draft["technical"])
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
      }.buttonStyle(.borderless).labelStyle(.titleAndIcon).fixedSize()
    }
  }
#endif
