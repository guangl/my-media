import Foundation
import SwiftUI
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
#endif

struct SmartListTests {
  private let original = SmartList(
    id: "待看电影", rules: CatalogRules(values: ["watch": "new"], order: "added_desc"))
  private let other = CatalogRules(values: ["hdr": "yes"], order: "size_desc")

  @Test func savingEditedRulesInPlaceAndRenamingKeepsUnrelatedLists() {
    var lists = LibraryLists(saved: [original.id: original.rules, "高动态范围": other])
    var rules = original.rules
    rules["favorite"] = "yes"
    rules.order = "rating_desc"
    let edited = lists.apply(rules, title: original.id, replacing: original)
    #expect(edited && lists.current == rules)
    let renamed = lists.apply(
      rules, title: "  收藏待看 ", replacing: SmartList(id: original.id, rules: rules))
    #expect(renamed)
    #expect(lists.saved == ["收藏待看": rules, "高动态范围": other])
  }

  @Test func rejectsConflictingOrStaleChangesBeforeModifyingCurrentFilters() {
    let initial = LibraryLists(current: other, saved: [original.id: original.rules, "高分": other])
    var lists = initial
    for title in [" ", "\n", "高分", "  高分\n"] {
      let rejected = lists.apply(original.rules, title: title, replacing: original)
      #expect(!rejected && lists == initial)
    }
    let invalid = CatalogRules(values: ["year": "202"])
    let failed = lists.apply(invalid, title: "另一年", replacing: original)
    #expect(!failed && lists == initial)
    let stale = SmartList(id: original.id, rules: other)
    let overwritten = lists.apply(other, title: "已改名", replacing: stale)
    let deleted = lists.remove(stale)
    #expect(!overwritten && !deleted && lists == initial)
    let removed = lists.remove(original)
    #expect(removed && lists.current == other && lists.saved == ["高分": other])
    let revived = lists.apply(other, title: original.id, replacing: original)
    #expect(!revived && lists.saved[original.id] == nil)
  }

  @Test func sidebarSavePreservesLibraryFiltersAfterReopening() throws {
    let suite = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: suite))
    defer { storage.removePersistentDomain(forName: suite) }
    let key = LibraryLists.key("mac", "movies")
    let current = CatalogRules(order: "pinyin_asc")
    var lists = LibraryLists(current: current, saved: [original.id: original.rules])
    let updated = lists.apply(other, title: "大银幕", replacing: original, activate: false)
    #expect(updated)
    lists.write(key, to: storage)
    #expect(
      LibraryLists.read(key, from: storage) == LibraryLists(current: current, saved: ["大银幕": other])
    )
    #expect(LibraryLists.read(LibraryLists.key("mac", "shows"), from: storage) == LibraryLists())
  }

  #if os(macOS)
    @Test @MainActor func twoLibraryWindowsSeeChangesWithoutOverwritingAnOlderDraft() async throws {
      let key = LibraryLists.key(UUID().uuidString, "series")
      let initial = LibraryLists(current: other, saved: [original.id: original.rules])
      initial.write(key)
      defer { UserDefaults.standard.removeObject(forKey: key) }
      var first: Binding<LibraryLists>?
      var second: Binding<LibraryLists>?
      let panel = LibraryRegressionWindow(
        StoredLibraryLists(key) { lists in
          Text("媒体库").onAppear { first = lists }
        })
      defer { panel.unmount() }
      let sidebar = LibraryRegressionWindow(
        StoredLibraryLists(key) { lists in
          Text("智能列表").onAppear { second = lists }
        })
      defer { sidebar.unmount() }
      try await panel.wait { first != nil && second != nil }
      let browser = try #require(first)
      let editor = try #require(second)
      let renamed = editor.wrappedValue.apply(
        original.rules, title: "周末待看", replacing: original, activate: false)
      #expect(renamed)
      try await panel.wait { browser.wrappedValue.saved["周末待看"] == original.rules }
      let deleted = browser.wrappedValue.remove(original)
      #expect(!deleted)
      let updated = LibraryLists.read(key)
      #expect(updated.saved == ["周末待看": original.rules] && updated.current == other)
    }

    @Test(ExclusiveAppKitInput())
    @MainActor func cancellingAfterTypingLeavesSavedRulesAndActiveFiltersUntouched() async throws {
      let key = LibraryLists.key(UUID().uuidString, "movie")
      let initial = LibraryLists(current: other, saved: [original.id: original.rules])
      initial.write(key)
      defer { UserDefaults.standard.removeObject(forKey: key) }
      let panel = SubscriptionWindow(
        StoredLibraryLists(key) { lists in
          CatalogFilters(lists: lists, editing: original)
        })
      do {
        defer { panel.close() }
        // A macOS grouped form presents the field label outside the editor.
        try await panel.wait("saved name") { panel.fields.first?.stringValue == original.id }
        try panel.fill("周末电影")
        try await panel.wait("draft name") { panel.fields.first?.stringValue == "周末电影" }
      }
      #expect(LibraryLists.read(key) == initial)
    }

    @Test @MainActor func editingSmartListStartsWithSavedConditionsWithoutApplying() async throws {
      let initial = LibraryLists(current: other, saved: [original.id: original.rules])
      var lists = initial
      let binding = Binding(get: { lists }, set: { lists = $0 })
      try await render(
        CatalogFilters(lists: binding, editing: original),
        snapshot: ProcessInfo.processInfo.environment["MYMEDIA_SMART_LIST_PROOF"])
      try await render(CatalogFilters(lists: binding, searching: true))
      #expect(lists == initial)
    }
  #endif
}
