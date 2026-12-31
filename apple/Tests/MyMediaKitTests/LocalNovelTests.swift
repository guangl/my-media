import Foundation
import MyMediaAPI
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import SwiftUI
#endif

struct LocalNovelTests {
  @Test func sectionsMatchWebUTF16Windows() async throws {
    let intro = "前言\r\n第一章\n" + String(repeating: "文", count: 30_000) + "\r\n"
    let original = intro + String(repeating: "字", count: 40_000)
    let parts = try await NovelText.split(original)
    #expect(parts.count == 3)
    #expect(parts.first == intro)
    #expect(parts.joined() == original)
    #expect(parts.allSatisfy { !$0.isEmpty && $0.utf16.count <= 32_768 })
    let prefix = String(repeating: "a", count: 32_767)
    for end in ["🪶", "\r\n"] {
      let pair = try await NovelText.split(prefix + end + "尾声")
      #expect(pair == [prefix, end + "尾声"])
    }
    let exact = try await NovelText.split(prefix + "页")
    #expect(exact == [prefix + "页"])
    let empty = try await NovelText.split("")
    #expect(empty.isEmpty)
  }

  @Test func progressRoundTripsAcrossSectionBoundaries() {
    for count in [1, 2, 3, 100, 1001] {
      for part in 0..<count {
        let location = NovelLocation(part: part)
        let decoded = NovelLocation(fraction: location.fraction(count: count), count: count)
        #expect(decoded == location)
      }
    }
    let midway = NovelLocation(fraction: 0.7, count: 2)
    #expect(midway.part == 1)
    #expect(abs(midway.offset - 0.4) < 0.000001)
    #expect(midway.fraction(count: 2) == 0.7)
    #expect(NovelLocation(fraction: 1.5, count: 12) == NovelLocation(part: 11, offset: 1))
    for value in [Double.nan, .infinity, -2, 0] {
      #expect(NovelLocation(fraction: value, count: 4) == NovelLocation(part: 0))
    }
    #expect(NovelLocation(fraction: 1, count: 0).fraction(count: 0) == 0)
  }

  @Test func searchKeepsOriginalChapterIndexes() async throws {
    let units = [("第一卷 港口", "第一章 夜雨"), ("第二卷 北岸", "第一章 天明"), ("", "OPS/PartA.xhtml")]
      .map { group, title in
        var unit = Mymedia_V1_ContentUnit()
        unit.group = group
        unit.title = title
        return unit
      }
    let queries = [
      ("  ", [0, 1, 2]), ("第一章", [0, 1]), ("北岸　第一章", [1]), ("２", [1]),
      ("parta", [2]), ("雨 北岸", []),
    ]
    for (query, expected) in queries {
      let indexes = try await NovelText.matches(units, query: query)
      #expect(indexes == expected)
    }
  }

  #if os(macOS)
    @MainActor @Test func restoresOffsetInsideSecondSectionWithoutReportingTheTop() async throws {
      var reports: [LocalMediaPosition] = []
      let start = LocalMediaPosition(index: 1, fraction: 0.7)
      let context = LocalMediaContext(
        item: Clip(), units: [.init(), .init()], total: 2, start: start,
        audioURL: URL(filePath: "/unused"), page: { _ in Data() },
        chapter: { index in
          #expect(index == 1)
          return String(repeating: "前", count: 32_768)
            + String(repeating: "雪落在窗前。\n", count: 180)
        },
        report: { reports.append($0) }, autoPlay: false, previousFile: nil, nextFile: nil)
      let panel = LibraryRegressionWindow(LocalNovelReader(context: context))
      defer { panel.unmount() }
      try await panel.wait {
        guard let scroll = panel.controls(NSScrollView.self).first,
          let document = scroll.documentView
        else { return false }
        let extent = document.bounds.height - scroll.documentVisibleRect.height
        return !reports.isEmpty && extent > 0
          && abs(scroll.documentVisibleRect.minY / extent - 0.4) < 0.005
      }
      #expect(reports == [start])
    }
  #endif
}
