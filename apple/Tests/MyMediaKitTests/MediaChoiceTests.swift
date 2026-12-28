import Foundation
import SwiftUI
import Testing

@testable import MyMediaUI

#if os(macOS)
  import AppKit
#endif

@MainActor
struct MediaChoiceTests {
  @Test func defaultControlsUseTheSameBlueAsTheWebGallery() {
    let light = Color(red: 36 / 255, green: 91 / 255, blue: 212 / 255)
    let dark = Color(red: 134 / 255, green: 181 / 255, blue: 1)
    for (scheme, blue) in [(ColorScheme.light, light), (.dark, dark)] {
      #expect(MediaPalette.fill(nil, scheme: scheme) == blue)
      #expect(MediaPalette.link(nil, scheme: scheme) == blue)
      #expect(MediaPalette.ink(for: nil, scheme: scheme) == (scheme == .dark ? .black : .white))
      let custom = MediaPalette.fill([0.8, 0.3, 0.4], scheme: scheme)
      #expect(custom == Color(red: 0.8, green: 0.3, blue: 0.4))
    }
  }

  @Test func appearanceCardsKeepStoredValuesAndAdaptToLargerText() throws {
    let stored: [(String, ColorScheme?)] = [("跟随系统", nil), ("浅色", .light), ("深色", .dark)]
    #expect(MediaAppearance.allCases.map(\.rawValue) == stored.map(\.0))
    for (name, scheme) in stored {
      let data = try JSONEncoder().encode(name)
      let option = try JSONDecoder().decode(MediaAppearance.self, from: data)
      #expect(option.scheme == scheme)
      #expect(try JSONEncoder().encode(option) == data)
      let picker = MediaAppearancePicker("外观", selection: .constant(option)).frame(width: 320)
      let regular = try #require(ImageRenderer(content: picker).cgImage)
      let large = try #require(
        ImageRenderer(content: picker.dynamicTypeSize(.accessibility1)).cgImage)
      #expect(regular.width == 320 && large.width == 320)
      #expect(regular.height > 60)
      #expect(large.height >= Int(MediaMetrics.height) * 3)
      #expect(large.height > regular.height)
    }
  }

  @Test func keyboardSelectionUsesVisualOrderAndStopsAtEdges() {
    let group = MediaChoiceGroup(
      "状态", selection: .constant("all"),
      options: [("all", "不限"), ("yes", "已看"), ("no", "未看")])
    func next(
      _ key: KeyEquivalent, from value: String = "yes", horizontal: Bool = true,
      direction: LayoutDirection = .leftToRight
    ) -> String? {
      group.neighbor(of: value, key: key, horizontal: horizontal, direction: direction)
    }
    #expect(next(.leftArrow) == "all")
    #expect(next(.rightArrow) == "no")
    #expect(next(.leftArrow, direction: .rightToLeft) == "no")
    #expect(next(.rightArrow, direction: .rightToLeft) == "all")
    #expect(next(.upArrow, horizontal: false) == "all")
    #expect(next(.downArrow, horizontal: false, direction: .rightToLeft) == "no")
    #expect(next(.leftArrow, from: "all") == nil)
    #expect(next(.rightArrow, from: "no") == nil)
    #expect(next(.rightArrow, from: "missing") == nil)
    #expect(next(.upArrow) == nil)
    #expect(next(.leftArrow, horizontal: false) == nil)
  }

  @Test func narrowChoicesStackWithoutReducingTheTargetSize() throws {
    let group = MediaChoiceGroup(
      "条件分组", selection: .constant(1),
      options: [(0, "排序与观看进度"), (1, "版本与音视频"), (2, "作品资料")])
    let wide = try #require(ImageRenderer(content: group.frame(width: 520)).cgImage)
    let narrow = try #require(
      ImageRenderer(content: group.frame(width: 150).dynamicTypeSize(.accessibility3)).cgImage)
    #expect(wide.height >= Int(MediaMetrics.height))
    #expect(narrow.width == 150)
    #expect(narrow.height >= Int(MediaMetrics.height) * 3)
    #expect(narrow.height > wide.height * 2)
  }

  #if os(macOS)
    @Test(arguments: [ColorScheme.light, .dark])
    func boundSelectionMovesTheTintAndDisabledChoicesStayVisible(_ scheme: ColorScheme) throws {
      var wall = false
      let selection = Binding(get: { wall }, set: { wall = $0 })
      let group = MediaChoiceGroup(
        "视图", selection: selection, options: [(false, "时间表"), (true, "海报墙")]
      ).frame(width: 240).environment(\.colorScheme, scheme)
        .environment(\.mediaTint, [0.2, 0.8, 0.45])

      func samples(disabled: Bool = false) throws -> (left: NSColor, right: NSColor) {
        let image = try #require(ImageRenderer(content: group.disabled(disabled)).cgImage)
        let pixels = NSBitmapImageRep(cgImage: image)
        // Sample the fill away from the rounded corners and text.
        let left = try #require(pixels.colorAt(x: 12, y: image.height / 2)?.usingColorSpace(.sRGB))
        let right = try #require(
          pixels.colorAt(x: image.width - 12, y: image.height / 2)?.usingColorSpace(.sRGB))
        return (left, right)
      }

      let initial = try samples()
      #expect(initial.left.alphaComponent > initial.right.alphaComponent)
      #expect(initial.left.greenComponent - initial.left.redComponent > 0.4)
      selection.wrappedValue = true
      let changed = try samples()
      #expect(changed.right.alphaComponent > changed.left.alphaComponent)
      #expect(changed.right.greenComponent - changed.right.redComponent > 0.4)
      let disabled = try samples(disabled: true)
      #expect(disabled.right.alphaComponent > disabled.left.alphaComponent)
      #expect(disabled.right.alphaComponent < changed.right.alphaComponent)
    }
  #endif
}
