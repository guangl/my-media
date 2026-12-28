import SwiftUI
import Testing

@testable import MyMediaUI

#if os(macOS)
  import AppKit
  import Observation

  @MainActor @Observable private final class OptionSelection {
    var values: Set<Int> = [0, 1, 99]
  }
#endif

@MainActor
struct MediaOptionTests {
  private let options: [MediaOption<Int>] = [
    .init(0, "电影"), .init(1, "已锁定", disabled: true), .init(2, "剧集"),
  ]

  @Test func radioKeysFollowReadingOrderAndSkipDisabledOptions() {
    let group = MediaRadioGroup("媒体类型", selection: .constant(0), options: options)
    #expect(group.neighbor(of: 0, key: .rightArrow, direction: .leftToRight) == 2)
    #expect(group.neighbor(of: 2, key: .leftArrow, direction: .leftToRight) == 0)
    #expect(group.neighbor(of: 0, key: .leftArrow, direction: .rightToLeft) == 2)
    #expect(group.neighbor(of: 0, key: .downArrow, direction: .rightToLeft) == 2)
    #expect(group.neighbor(of: 2, key: .upArrow, direction: .leftToRight) == 0)
    #expect(group.neighbor(of: 2, key: .downArrow, direction: .leftToRight) == nil)
    #expect(group.neighbor(of: 1, key: .rightArrow, direction: .leftToRight) == nil)
  }

  @Test func allStateOnlyDescribesEnabledOptionsInTheCurrentList() {
    func state(_ selected: Set<Int>, _ items: [MediaOption<Int>]) -> MediaCheckState {
      MediaCheckboxGroup("类型", selection: .constant(selected), options: items, selectAll: true)
        .allState
    }
    #expect(state([1, 99], options) == .unchecked)
    #expect(state([0, 1, 99], options) == .mixed)
    #expect(state([0, 2], options) == .checked)
    #expect(state([1], [options[1]]) == .unchecked)
    #expect(state([], []) == .unchecked)
    #expect(MediaCheckState.mixed.rawValue == "部分选中")
  }

  @Test func groupsStackForNarrowWidthsAndAccessibilitySizes() throws {
    let radio = MediaRadioGroup("类型", selection: .constant(0), options: options)
    let checks = MediaCheckboxGroup(
      "类型", selection: .constant([2]), options: options, selectAll: true)
    let groups = VStack(spacing: 0) {
      radio
      checks
    }
    let wide = try #require(ImageRenderer(content: groups.frame(width: 500)).cgImage)
    let narrow = try #require(ImageRenderer(content: groups.frame(width: 114)).cgImage)
    let large = try #require(
      ImageRenderer(content: groups.frame(width: 500).dynamicTypeSize(.accessibility3)).cgImage)
    #expect(wide.height >= 2 * Int(MediaMetrics.height))
    #expect(narrow.width == 114)
    #expect(narrow.height >= 7 * Int(MediaMetrics.height))
    #expect(large.height >= 7 * Int(MediaMetrics.height))
    #expect(narrow.height > wide.height)
    #expect(large.height > wide.height)
  }

  @Test func compactChecksFitTwoColumnsUntilLabelsNeedMoreSpace() throws {
    let items = ["片名", "年份", "简介", "评分", "海报"].map { MediaOption($0, $0) }
    let checks = MediaCheckboxGroup(
      "导出", selection: .constant(["片名"]), options: items, selectAll: true)
    let regular = try #require(ImageRenderer(content: checks.frame(width: 275)).cgImage)
    let narrow = try #require(ImageRenderer(content: checks.frame(width: 179)).cgImage)
    let large = try #require(
      ImageRenderer(content: checks.frame(width: 275).dynamicTypeSize(.accessibility2)).cgImage)
    #expect(regular.height >= 4 * Int(MediaMetrics.height))
    #expect(regular.height < narrow.height)
    #expect(regular.height < large.height)
  }

  #if os(macOS)
    @Test(ExclusiveAppKitInput())
    func clickingAllPreservesLockedAndFilteredSelections() async throws {
      @Bindable var selection = OptionSelection()
      let group = MediaCheckboxGroup(
        "类型", selection: $selection.values, options: options, selectAll: true, vertical: true)
      let panel = SubscriptionWindow(
        group.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading))
      defer { panel.close() }
      let content = try #require(panel.window.contentView)
      let rowHeight = MediaMetrics.height
      func click(_ row: Int, expecting values: Set<Int>) async throws {
        let offset = rowHeight / 2 + CGFloat(row) * (rowHeight + 2)
        let point = CGPoint(
          x: rowHeight / 2, y: content.isFlipped ? offset : content.bounds.height - offset)
        try panel.click(content.convert(point, to: nil))
        try await panel.wait("checkbox row \(row)") { selection.values == values }
      }
      try await click(0, expecting: [0, 1, 2, 99])
      try await click(2, expecting: [0, 1, 2, 99])
      try await click(0, expecting: [1, 99])
      try await click(3, expecting: [1, 2, 99])
      try await click(0, expecting: [0, 1, 2, 99])
    }

    @Test(arguments: [ColorScheme.light, .dark])
    func inactiveWindowsRetainTheLinkedTint(_ scheme: ColorScheme) throws {
      let tint = scheme == .light ? [0.1, 0.35, 0.15] : [0.2, 0.8, 0.3]
      let check = Toggle("记住选择", isOn: .constant(true))
        .toggleStyle(MediaCheckboxStyle())
        .environment(\.colorScheme, scheme)
        .environment(\.mediaTint, tint)
        .environment(\.appearsActive, false)
      let image = try #require(ImageRenderer(content: check).cgImage)
      let compact = try #require(ImageRenderer(content: check.labelsHidden()).cgImage)
      #expect(compact.width < image.width)
      #expect(compact.width >= Int(MediaMetrics.height))
      let pixels = NSBitmapImageRep(cgImage: image)
      let sample = try #require(pixels.colorAt(x: 3, y: image.height / 2)?.usingColorSpace(.sRGB))
      #expect(sample.alphaComponent > 0.9)
      #expect(sample.greenComponent - sample.redComponent > 0.2)
    }
  #endif
}
