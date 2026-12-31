import Foundation
import MyMediaAPI
import SwiftUI
import Testing

@testable import MyMediaKit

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
  let bad = lists.replace("精选", matching: rules, with: invalid)
  let missing = lists.replace("已移除", matching: rules, with: draft)
  let stale = lists.replace("精选", matching: CatalogRules(), with: draft)
  #expect(!bad && !missing && !stale && lists == original)
  let updated = lists.replace("精选", matching: rules, with: draft)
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
  let replaced = lists.replace("收藏", matching: CatalogRules(), with: draft)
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
