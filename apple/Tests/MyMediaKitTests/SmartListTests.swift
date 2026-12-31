import Foundation
import MyMediaAPI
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
        snapshot: ProcessInfo.processInfo.environment["MYMEDIA_SMART_LIST_EDITOR_PROOF"])
      try await render(CatalogFilters(lists: binding, searching: true))
      #expect(lists == initial)
    }
  #endif
}

@Test func smartListRenamePreservesExistingRulesAndRejectsConflicts() throws {
  let raw = """
    {"current":{"values":{"favorite":"yes"},"order":"","state":""},
    "saved":{"片单":{"values":{"watch":"new"},"order":"added_desc","state":"ready"},
    "另一份":{"values":{},"order":"","state":""}}}
    """
  var lists = try JSONDecoder().decode(LibraryLists.self, from: Data(raw.utf8))
  let original = lists
  for name in ["  ", "片单", " 另一份 ", "坏\0名"] {
    let accepted = lists.rename("片单", to: name)
    #expect(!accepted)
    #expect(lists == original)
  }
  let missing = lists.rename("已移除", to: "其他")
  #expect(!missing && lists == original)
  let renamed = lists.rename("片单", to: "  最近未看\n")
  #expect(renamed && lists.current == original.current)
  #expect(lists.saved["片单"] == nil)
  #expect(lists.saved["最近未看"] == original.saved["片单"])
  #expect(lists.saved["另一份"] == original.saved["另一份"])
}

@Test func smartListUpdateRejectsInvalidOrOutdatedDrafts() throws {
  let rules = CatalogRules(values: ["favorite": "yes"])
  let draft = CatalogRules(values: ["minRating": "8.5", "watch": "new"], order: "rating_desc")
  var lists = LibraryLists(saved: ["精选": rules, "保留": rules])
  let original = lists
  let invalid = CatalogRules(values: ["minRating": "8", "maxRating": "5"])
  let bad = lists.apply(invalid, title: "精选", replacing: SmartList(id: "精选", rules: rules))
  let missing = lists.apply(draft, title: "已移除", replacing: SmartList(id: "已移除", rules: rules))
  let stale = lists.apply(draft, title: "精选", replacing: SmartList(id: "精选", rules: CatalogRules()))
  #expect(!bad && !missing && !stale && lists == original)
  let updated = lists.apply(draft, title: "精选", replacing: SmartList(id: "精选", rules: rules))
  #expect(updated && lists.current == draft)
  #expect(lists.saved == ["精选": draft, "保留": rules])
  let data = try JSONEncoder().encode(lists)
  #expect(try JSONDecoder().decode(LibraryLists.self, from: data) == lists)
}

@Test func smartListsRejectWhitespaceBeforeSendingSearchCriteria() {
  var lists = LibraryLists(saved: ["收藏": CatalogRules()])
  var draft = CatalogRules()
  draft["actors"] = "  \n　"
  let created = lists.apply(draft, title: "演员")
  let replaced = lists.apply(
    draft, title: "收藏", replacing: SmartList(id: "收藏", rules: CatalogRules()))
  #expect(!created && !replaced && lists.saved == ["收藏": CatalogRules()])
  draft["actors"] = ""
  #expect(draft.valid && draft.values.isEmpty)
}

@Test func smartListSummaryLabelsSelectionsAcrossFilterGroups() {
  let rules = CatalogRules(
    values: [
      "watch": "progress", "chinese": "hard", "hdr": "no", "resolution": "4k",
      "year": "2024", "minRating": "8.5", "sidecar": "yes",
    ], order: "last_watch_desc")
  #expect(
    rules.smartListSummary
      == "观看中 · 中文字幕 仅硬字幕 · 4K 及以上 · 无HDR · 有外挂字幕 · 最低评分 8.5 · 年份 2024 · 上次观看降序")
  #expect(CatalogRules().smartListSummary == "全部作品 · 默认排序")
  #expect(CatalogRules(order: "random").smartListSummary == "随机排序")
  #expect(CatalogRules(order: "pinyin_asc").smartListSummary == "片名拼音升序")
  let legacy = CatalogRules(values: ["range": "hlg"], order: "date", state: "ready")
  #expect(legacy.smartListSummary == "状态 ready · range hlg · 排序 date")
}

@Test func phoneFiltersApplyCriteriaWithoutChangingRankOrScope() {
  let rules = CatalogRules(
    values: ["genres": "动作", "watch": "new"], order: "random", state: "ready")
  for library in [nil, "movies"] {
    let unfiltered = CatalogQuery.filteredWorkSearch("海", library: library, rules: CatalogRules())
    #expect(unfiltered == CatalogQuery.workSearch("海", library: library))
    let query = CatalogQuery.filteredWorkSearch("海", library: library, rules: rules)
    let request = query.request(after: "next")
    #expect(request.sort.isEmpty && request.filter.isEmpty)
    #expect(request.query == "海" && request.searchGroup == "work")
    #expect(request.libraryID == library ?? "")
    #expect(request.allLibraries == (library == nil))
    #expect(request.after == "next")
    #expect(request.criteria.map(\.value) == ["动作", "new"])
  }
}

#if os(macOS)
  @Test @MainActor func smartListManagementAndIsolatedPhoneSearchRender() async throws {
    let rules = CatalogRules(values: ["watch": "new", "favorite": "yes"], order: "added_desc")
    let lists = LibraryLists(
      current: rules,
      saved: [
        "收藏里还没看的": rules,
        "高清佳片": CatalogRules(
          values: ["resolution": "4k", "minRating": "8.5"], order: "rating_desc"),
      ])
    try await render(
      CatalogFilters(lists: .constant(lists)).frame(width: 460, height: 560),
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_SMART_LIST_PROOF"])
    try await render(CatalogFilters(lists: .constant(lists), searching: true))
    let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)
    let library = Mymedia_V1_Library.with {
      $0.id = "movies"
      $0.kind = "movie"
      $0.name = "电影"
    }
    let key = LibraryLists.key(client.address, library.id)
    defer { UserDefaults.standard.removeObject(forKey: key) }
    lists.write(key)
    try await render(
      VStack {
        CatalogSearch(
          client: client, selected: library, libraries: [library], library: .constant(library.id),
          search: "山", allLibraries: true, phoneSearch: true)
      })
    #expect(LibraryLists.read(key) == lists)
  }
#endif
