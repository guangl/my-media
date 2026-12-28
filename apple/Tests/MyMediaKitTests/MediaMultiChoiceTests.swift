import SwiftUI
import Testing

@testable import MyMediaUI

#if os(macOS)
  import AppKit
#endif

@MainActor
struct MediaMultiChoiceTests {
  private let options: [MediaOption<Int>] = [
    .init(0, "电影"), .init(1, "剧集"), .init(2, "电影原声", disabled: true),
    .init(3, "4K 电影"), .init(4, "电影花絮", disabled: true),
  ]

  @Test func summaryUsesOptionOrderAndCountsUnlistedValues() {
    func summary(_ selection: Set<Int>) -> String {
      MediaMultiChoice("类型", selection: .constant(selection), options: options).summary
    }
    #expect(summary([]) == "请选择")
    #expect(summary([3, 0]) == "电影、4K 电影")
    #expect(summary([3, 0, 2, 99]) == "电影、电影原声 等 4 项")
    #expect(summary([99]) == "已选 1 项")
  }

  @Test func resultsIgnoreWhitespaceAndCaseButKeepDisabledOptionsVisible() {
    let all = MediaChoiceResults(options, query: " \n ")
    #expect(!all.filtered)
    #expect(all.options.map(\.value) == [0, 1, 2, 3, 4])
    #expect(all.available == [0, 1, 3])
    let search = MediaChoiceResults(options, query: " 4k\n")
    #expect(search.filtered)
    #expect(search.options.map(\.value) == [3])
    #expect(MediaChoiceResults(options, query: "音乐").options.isEmpty)
    #expect(MediaChoiceResults(options, query: "原声").available.isEmpty)
  }

  @Test func bulkActionsLeaveDisabledFilteredAndUnlistedSelectionsAlone() {
    var selected: Set<Int> = [0, 1, 2, 99]
    let selection = Binding(get: { selected }, set: { selected = $0 })
    let results = MediaChoiceResults(options, query: "电影")
    let all = selection.mediaChecked(results.available)
    #expect(!all.wrappedValue)
    all.wrappedValue = true
    #expect(selected == [0, 1, 2, 3, 99])
    #expect(all.wrappedValue)
    all.wrappedValue = false
    #expect(selected == [1, 2, 99])
  }

  @Test func compactWidthsStackOrHideTheTitle() throws {
    let picker = MediaMultiChoice("媒体类型", selection: .constant([0, 1, 2]), options: options)
    let wide = try #require(ImageRenderer(content: picker.frame(width: 440)).cgImage)
    let narrow = try #require(ImageRenderer(content: picker.frame(width: 144)).cgImage)
    let hidden = try #require(
      ImageRenderer(content: picker.labelsHidden().frame(width: 144)).cgImage)
    #expect(narrow.height > wide.height)
    #expect(hidden.height == wide.height)
    #expect(hidden.width == 144)
  }

  #if os(macOS)
    @Test func searchingAndClearingRestoresTheResultsList() async throws {
      let panel = MediaMultiChoicePanel(
        title: "媒体类型", selection: .constant([2]), options: options)
      let host = SubscriptionWindow(panel, width: 300)
      defer { host.close() }
      func hasResults() -> Bool { !host.controls(NSScrollView.self).isEmpty }
      try await host.wait("options") { hasResults() && !host.fields.isEmpty }
      try host.fill("没有这一项")
      try await host.wait("no results") { !hasResults() }
      try host.fill("")
      try await host.wait("restored options") { hasResults() }
    }
  #endif
}
