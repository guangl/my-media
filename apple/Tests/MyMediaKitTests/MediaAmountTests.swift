import SwiftUI
import Testing

@testable import MyMediaUI

#if os(macOS)
  import AppKit
#endif

@Test @MainActor func amountControlsValidatePresetsInputAndSteps() {
  var seconds = 0
  let amount = MediaAmount(
    "续播回退", Binding(get: { seconds }, set: { seconds = $0 }), 0...120, "秒",
    [0, 10, 5, 10, -1, 121, 120])
  #expect(amount.choices == [0, 10, 5, 120])
  #expect(amount.next(-1) == nil)
  #expect(amount.next(1) == 1)
  seconds = 120
  #expect(amount.next(-1) == 119)
  #expect(amount.next(1) == nil)
  #expect(amount.parsed(" 37 ") == 37)
  #expect(amount.parsed("0") == 0)
  #expect(amount.parsed("120") == 120)
  for invalid in ["", "-1", "121", "5秒", "1.5", "9999999999999999999999"] {
    #expect(amount.parsed(invalid) == nil)
  }
  #expect(seconds == 120)
  let upper = MediaAmount("上限", .constant(.max), 0...Int.max, "", [])
  #expect(upper.next(1) == nil)
  let cache = MediaAmount("上限", .constant(128), 64...8192, "MiB", [64, 65, 128, 9216], step: 64)
  #expect(cache.choices == [64, 128])
  #expect(cache.next(1) == 192)
  #expect(cache.next(-1) == 64)
  #expect(cache.parsed("127") == nil)
  #expect(cache.parsed("192") == 192)
  #expect(cache.next(.max) == nil)
  let offset = MediaAmount("偏移", .constant(-1), -3...5, "秒", [-3, -2, 1, 4, 5], step: 2)
  #expect(offset.choices == [-3, 1, 5])
}

#if os(macOS)
  @Test @MainActor func amountControlsFitNarrowAndWideRows() async throws {
    let row = MediaAmount("标记为已看", .constant(100), 50...100, "%", [75, 90, 100])
    let narrow = NSHostingView(rootView: row.frame(width: 195)).fittingSize
    let wide = NSHostingView(rootView: row.frame(width: 460)).fittingSize
    #expect(narrow.height > wide.height)
    #expect(wide.height >= MediaMetrics.height)
    for scheme in [ColorScheme.light, .dark] {
      try await render(
        VStack {
          MediaAmount("快退", .constant(15), 0...120, "秒", [5, 10, 15]).frame(width: 460)
          row.frame(width: 195)
          MediaAmount("海报间距", .constant(4), 4...36, "pt", [4, 8, 12]).disabled(true)
            .frame(width: 250)
        }.environment(\.colorScheme, scheme))
    }
  }
#endif
