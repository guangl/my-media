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

  static func key(_ address: String, _ library: String) -> String {
    "MyMedia.filters." + address + "/" + library
  }

  static func read(_ key: String, from storage: UserDefaults = .standard) -> Self {
    guard let data = storage.data(forKey: key),
      let lists = try? JSONDecoder().decode(Self.self, from: data)
    else { return Self() }
    return lists
  }

  func write(_ key: String, to storage: UserDefaults = .standard) {
    if let data = try? JSONEncoder().encode(self) { storage.set(data, forKey: key) }
  }
}

struct CatalogFilters: View {
  @Binding var lists: LibraryLists
  @Environment(\.dismiss) private var dismiss
  @State private var draft: CatalogRules
  @State private var name = ""

  init(lists: Binding<LibraryLists>) {
    _lists = lists
    _draft = State(initialValue: lists.wrappedValue.current)
  }

  var body: some View {
    NavigationStack {
      Form {
        if !lists.saved.isEmpty {
          Section("智能列表") {
            ForEach(lists.saved.keys.sorted(), id: \.self) { key in
              HStack {
                Button(key) {
                  if let rules = lists.saved[key] {
                    lists.current = rules
                    dismiss()
                  }
                }
                Spacer()
                Button("删除", systemImage: "trash", role: .destructive) {
                  lists.saved.removeValue(forKey: key)
                }.labelStyle(.iconOnly)
              }.buttonStyle(.borderless)
            }
          }
        }
        viewing
        metadata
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
              lists.current = draft
              if !title.isEmpty { lists.saved[title] = draft }
              dismiss()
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
      Button("重置条件") { draft = CatalogRules() }
      Picker("排序", selection: $draft.order) {
        Text("默认 / 搜索相关度").tag("")
        Text("路径升序").tag("path_asc")
        Text("路径降序").tag("path_desc")
      }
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
      Picker("资料来源", selection: $draft["provider"]) {
        Text("全部").tag("")
        ForEach(["bangumi", "tmdb", "tvmaze", "wikidata", "local"], id: \.self) {
          Text($0).tag($0)
        }
      }
    }
  }

  private var metadata: some View {
    Section("资料条件") {
      TextField("最低评分（0–10）", text: $draft["minRating"])
      TextField("最高评分（0–10）", text: $draft["maxRating"])
      TextField("年份，如 2025", text: $draft["year"])
      TextField("年代，如 2020", text: $draft["decade"])
      if !draft.valid { Text("请检查评分范围、四位年份、年代和输入长度。").foregroundStyle(.red) }
      TextField("类型", text: $draft["genres"])
      TextField("标签", text: $draft["tags"])
      TextField("制作公司", text: $draft["companies"])
      TextField("演员", text: $draft["actors"])
      TextField("导演", text: $draft["directors"])
      TextField("声优", text: $draft["voices"])
      TextField("技术信息包含", text: $draft["technical"])
    }
  }
}
