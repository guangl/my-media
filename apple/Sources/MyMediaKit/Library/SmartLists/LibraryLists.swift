import Foundation
import SwiftUI

struct SmartList: Identifiable, Equatable {
  let id: String
  let rules: CatalogRules
}

struct LibraryLists: Codable, Equatable {
  var current = CatalogRules()
  var saved: [String: CatalogRules] = [:]

  mutating func select(_ title: String) -> Bool {
    guard let rules = saved[title] else { return false }
    current = rules
    return true
  }

  func nameIssue(_ title: String, replacing original: SmartList?) -> String? {
    if title.contains("\0") { return "列表名称包含无效字符。" }
    if let original {
      guard saved[original.id] == original.rules else {
        return "列表已在其他窗口更改或删除，请重新打开。"
      }
      if title.isEmpty { return "请输入列表名称。" }
    }
    if title != original?.id && saved[title] != nil { return "名称已存在，请换一个名称。" }
    return nil
  }

  mutating func apply(
    _ rules: CatalogRules, title: String, replacing original: SmartList? = nil,
    activate: Bool = true
  ) -> Bool {
    let name = title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard rules.valid, nameIssue(name, replacing: original) == nil else { return false }
    if let original { saved.removeValue(forKey: original.id) }
    if !name.isEmpty { saved[name] = rules }
    if activate { current = rules }
    return true
  }

  mutating func remove(_ original: SmartList) -> Bool {
    guard saved[original.id] == original.rules else { return false }
    saved.removeValue(forKey: original.id)
    return true
  }

  static func key(_ address: String, _ library: String) -> String {
    "MyMedia.filters." + address + "/" + library
  }

  static func read(
    _ key: String, from storage: UserDefaults = .standard
  ) -> Self {
    decode(storage.data(forKey: key))
  }

  static func decode(_ data: Data?) -> Self {
    guard let data, let lists = try? JSONDecoder().decode(Self.self, from: data)
    else { return Self() }
    return lists
  }

  func write(_ key: String, to storage: UserDefaults = .standard) {
    if let data = try? JSONEncoder().encode(self) { storage.set(data, forKey: key) }
  }
}

// Each library view observes the same local settings as the sidebar, including
// changes from another window. Write only on explicit edits, never on appearance.
struct StoredLibraryLists<Content: View>: View {
  @AppStorage private var data: Data?
  let content: (Binding<LibraryLists>) -> Content

  init(_ key: String, @ViewBuilder content: @escaping (Binding<LibraryLists>) -> Content) {
    _data = AppStorage(key)
    self.content = content
  }

  var body: some View {
    content(
      Binding(
        get: { LibraryLists.decode(data) },
        set: { if let value = try? JSONEncoder().encode($0) { data = value } }
      ))
  }
}
