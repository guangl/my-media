import SwiftUI
import Testing

@testable import MyMediaUI

#if os(macOS)
  import AppKit
  import Observation

  @MainActor @Observable private final class ChipSelection {
    var values: Set<String> = []
  }
#endif

@MainActor
struct MediaFilterChipsTests {
  private let options = [
    MediaOption("", "全部"), MediaOption("locked", "锁定", disabled: true),
    MediaOption("watched", "已看"),
  ]

  @Test func singleChoiceCanClearTheFilterWithoutRepeatingChanges() {
    var writes = [String]()
    let selection = Binding(get: { writes.last ?? "watched" }, set: { writes.append($0) })
    let chips = MediaFilterChips("观看状态", selection: selection, options: options)
    chips.choose(options[1])
    chips.choose(options[2])
    #expect(writes.isEmpty)
    chips.choose(options[0])
    chips.choose(options[0])
    #expect(writes == [""])
    chips.choose(options[2])
    #expect(writes == ["", "watched"])
  }

  @Test func multipleChoicesPreserveDisabledAndHiddenValues() {
    var values: Set<String> = ["locked", "hidden"]
    let selection = Binding(get: { values }, set: { values = $0 })
    let chips = MediaFilterChips("标签", selections: selection, options: options)
    chips.choose(options[1])
    chips.choose(options[2])
    #expect(values == ["locked", "hidden", "watched"])
    chips.choose(options[2])
    #expect(values == ["locked", "hidden"])
  }

  @Test func wrappingStartsBelowTheTallestChipEvenAtAnExactFit() throws {
    let flow = ChipFlow()
    #expect(flow.frames(for: [], width: 160).isEmpty)
    let tall = CGSize(width: 80, height: 78)
    let short = CGSize(width: 70, height: 44)
    let fit = try #require(flow.frames(for: [tall, short], width: .infinity).last?.maxX)
    let frames = flow.frames(for: [tall, short, short], width: fit)
    try #require(frames.count == 3)
    #expect(frames[0].maxX < frames[1].minX)
    #expect(frames[1].minY == 0 && frames[1].maxX == fit)
    #expect(frames[2].minX == 0 && frames[2].minY > frames[0].maxY)
  }

  @Test func longTitlesWrapWithoutMovingTheNextRowOnSelection() throws {
    let choices = [MediaOption(0, "仅显示已下载并且尚未观看的剧集"), MediaOption(1, "电影")]
    func render(_ selected: Set<Int>, width: CGFloat, size: DynamicTypeSize) throws -> CGImage {
      let chips = MediaFilterChips("筛选", selections: .constant(selected), options: choices)
        .frame(width: width).dynamicTypeSize(size)
      return try #require(ImageRenderer(content: chips).cgImage)
    }
    let wide = try render([], width: 560, size: .large)
    let narrow = try render([], width: 130, size: .large)
    let selected = try render([0], width: 130, size: .large)
    let large = try render([0, 1], width: 130, size: .accessibility2)
    #expect(narrow.width == 130 && large.width == 130)
    #expect(narrow.height > wide.height * 2)
    #expect(selected.height == narrow.height)
    #expect(large.height >= narrow.height)
  }

  #if os(macOS)
    @Test(ExclusiveAppKitInput(), arguments: [true, false])
    func clickingAllClearsOnlyAnEnabledFilter(_ disabled: Bool) async throws {
      var value = "watched"
      let selection = Binding(get: { value }, set: { value = $0 })
      let group = MediaFilterChips("观看状态", selection: selection, options: options)
        .disabled(disabled)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .environment(\.layoutDirection, .leftToRight)
      let panel = SubscriptionWindow(group, width: 240)
      defer { panel.close() }
      let view = try #require(panel.window.contentView)
      let offset = MediaMetrics.height / 2
      let point = CGPoint(x: offset, y: view.isFlipped ? offset : view.bounds.height - offset)
      try panel.click(view.convert(point, to: nil))
      try await panel.wait("clear filter") { value == (disabled ? "watched" : "") }
    }

    @Test(
      ExclusiveAppKitInput(),
      .enabled("Requires keyboard navigation") {
        await MainActor.run { NSApplication.shared.isFullKeyboardAccessEnabled }
      }, arguments: [LayoutDirection.leftToRight, .rightToLeft])
    func tabSkipsLockedChipsAndClickingKeepsNeighborsInPlace(_ direction: LayoutDirection)
      async throws
    {
      @Bindable var selection = ChipSelection()
      let choices = [
        MediaOption("movies", "电影"), MediaOption("locked", "锁定", disabled: true),
        MediaOption("series", "剧集"),
      ]
      let group = MediaFilterChips("类型", selections: $selection.values, options: choices)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .environment(\.layoutDirection, direction)
      let panel = SubscriptionWindow(group, width: 240)
      defer { panel.close() }
      let window = panel.window
      window.recalculateKeyViewLoop()
      window.makeFirstResponder(nil)
      func next() async throws -> CGRect {
        let current = window.firstResponder
        window.selectNextKeyView(nil)
        try await panel.wait("next chip") { window.firstResponder !== current }
        let view = try #require(window.firstResponder as? NSView)
        return view.convert(view.bounds, to: nil)
      }
      let first = try await next()
      let last = try await next()
      #expect(direction == .leftToRight ? first.maxX < last.minX : first.minX > last.maxX)
      #expect(first.midY == last.midY)
      try panel.click(CGPoint(x: (first.midX + last.midX) / 2, y: first.midY))
      try await panel.wait("locked chip stays off") { selection.values.isEmpty }
      try panel.click(CGPoint(x: first.midX, y: first.midY))
      try await panel.wait("select movies") { selection.values == ["movies"] }
      window.makeFirstResponder(nil)
      #expect(try await next() == first)
      #expect(try await next() == last)
      try panel.click(CGPoint(x: last.midX, y: last.midY))
      try await panel.wait("select both") { selection.values == ["movies", "series"] }
    }
  #endif
}
