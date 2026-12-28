#if os(macOS)
  import AppKit
  import Observation
  import SwiftUI
  import Testing

  @testable import MyMediaUI

  @MainActor @Observable private final class SearchModel {
    var query = ""
    var loading = false
    var focused = false
    var submissions = 0
  }

  private struct SearchFixture: View {
    let model: SearchModel
    @FocusState private var focus: Bool

    var body: some View {
      @Bindable var model = model
      MediaSearchField("搜索电影或剧集", text: $model.query, loading: model.loading, focus: $focus)
        .onChange(of: focus) { model.focused = focus }
        .onSubmit { model.submissions += 1 }
    }
  }

  @MainActor
  struct MediaSearchFieldTests {
    private func clickClear(_ host: SubscriptionWindow, input: NSTextField) throws {
      let frame = input.convert(input.bounds, to: nil)
      try host.click(CGPoint(x: frame.maxX + 6 + MediaMetrics.inlineHeight / 2, y: frame.midY))
    }

    @Test(ExclusiveAppKitInput())
    func loadingDoesNotInterruptChineseComposition() async throws {
      let model = SearchModel()
      let host = SubscriptionWindow(SearchFixture(model: model), width: 200)
      defer { host.close() }
      try await host.wait("search editor") { !host.fields.isEmpty }
      let input = try #require(host.fields.first)
      try #require(host.window.makeFirstResponder(input))
      let editor = try #require(input.currentEditor() as? NSTextView)
      let selection = NSRange(location: NSNotFound, length: 0)
      editor.setMarkedText(
        "ying", selectedRange: NSRange(location: 4, length: 0), replacementRange: selection)
      model.loading = true
      try await host.wait("preserve marked text") { model.focused && editor.hasMarkedText() }
      #expect(input.currentEditor() === editor)
      editor.insertText("影", replacementRange: selection)
      try await host.wait("committed Chinese text") { model.query == "影" }
      #expect(model.submissions == 0)
    }

    @Test(ExclusiveAppKitInput())
    func loadingKeepsTheEditorAndClearingRestoresFocusWithoutSubmitting() async throws {
      let model = SearchModel()
      let host = SubscriptionWindow(SearchFixture(model: model), width: 180)
      defer { host.close() }
      try await host.wait("search editor") { !host.fields.isEmpty }
      let input = try #require(host.fields.first)
      try host.fill("  电影 第 2 季  ")
      try await host.wait("unmodified query") { model.query == "  电影 第 2 季  " }
      model.loading = true
      host.window.makeFirstResponder(nil)
      try await host.wait("loading with an unfocused editor") { !model.focused }
      #expect(host.fields.first === input)
      #expect(input.stringValue == "  电影 第 2 季  ")
      try clickClear(host, input: input)
      try await host.wait("clear and refocus") { model.query.isEmpty && model.focused }
      #expect(host.fields.first === input)
      #expect(model.submissions == 0)
    }

    @Test(ExclusiveAppKitInput())
    func disabledSearchCannotBeCleared() async throws {
      let model = SearchModel()
      model.query = "保留"
      let host = SubscriptionWindow(SearchFixture(model: model).disabled(true), width: 180)
      defer { host.close() }
      let input = try #require(host.controls(NSTextField.self).first { $0.stringValue == "保留" })
      #expect(!input.isEnabled || !input.isEditable)
      try clickClear(host, input: input)
      #expect(model.query == "保留")
      #expect(!model.focused)
    }

    @Test func narrowSearchLeavesRoomToEditAtLargeTypeSizes() async throws {
      let search = MediaSearchField("搜索电影或剧集", text: .constant("片名"))
        .dynamicTypeSize(.accessibility3)
      let host = SubscriptionWindow(search, width: 144)
      defer { host.close() }
      try await host.wait("compact search editor") { !host.fields.isEmpty }
      let input = try #require(host.fields.first)
      let frame = input.convert(input.bounds, to: nil)
      #expect(frame.width > 32)
      #expect(frame.minX > 0)
      #expect(frame.maxX + MediaMetrics.inlineHeight <= 144)
    }
  }
#endif
