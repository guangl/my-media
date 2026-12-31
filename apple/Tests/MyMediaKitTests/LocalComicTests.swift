import CoreGraphics
import Foundation
import ImageIO
import Testing

@testable import MyMediaKit

@MainActor
struct LocalComicTests {
  @Test func jumpUsesOneBasedPagesWithoutWrappingAtTheBounds() {
    let pages = LocalComicPages(total: 108, start: 99)
    #expect(pages.index == 99)
    #expect(pages.target(" 001 ") == 0)
    #expect(pages.target("108") == 107)
    for invalid in ["", "0", "-1", "1.5", "1e2", "+9", "109"] {
      #expect(pages.target(invalid) == nil)
    }
    for target in [-1, 99, 108] { pages.show(target) }
    #expect(pages.request == 0)
    #expect(LocalComicPages(total: 4, start: 4).index == 0)
    #expect(LocalComicPages(total: 4, start: -1).index == 0)
  }

  @Test func swipesFollowReadingDirectionAndIgnoreVerticalScrolling() {
    let pages = LocalComicPages(total: 3, start: 0)
    let left = CGSize(width: -75, height: 10)
    let right = CGSize(width: 75, height: 10)
    pages.swipe(CGSize(width: -20, height: 0), rightToLeft: false)
    pages.swipe(CGSize(width: -75, height: 90), rightToLeft: false)
    pages.swipe(right, rightToLeft: false)
    #expect(pages.index == 0)
    pages.swipe(left, rightToLeft: false)
    pages.swipe(right, rightToLeft: true)
    #expect(pages.index == 2)
    pages.swipe(left, rightToLeft: true)
    #expect(pages.index == 1)
  }

  @Test func decoderBoundsTheSourceAndDecodedPixelCount() throws {
    #expect(LocalComicDecoder.thumbnailLimit(width: 0, height: 1024) == nil)
    #expect(LocalComicDecoder.thumbnailLimit(width: .max, height: .max) == nil)
    #expect(LocalComicDecoder.thumbnailLimit(width: 10_000, height: 10_000) == nil)
    #expect(LocalComicDecoder.thumbnailLimit(width: 1200, height: 1800) == 1800)
    #expect(LocalComicDecoder.thumbnailLimit(width: 500, height: 30_000) == 6144)
    let square = try #require(LocalComicDecoder.thumbnailLimit(width: 8000, height: 8000))
    #expect(square * square <= 8 * 1024 * 1024)
  }

  @Test func onlyACompleteDecodedPageIsReportedAndRetryUsesTheSameIndex() async throws {
    let pages = LocalComicPages(total: 20_000, start: 100)
    var reports: [Int] = []
    await pages.load(pages.request) { _ in
      throw URLError(.timedOut)
    } report: {
      reports.append($0)
    }
    #expect(pages.failed && reports.isEmpty)
    pages.retry()
    await pages.load(pages.request) { _ in
      Data("not an image".utf8)
    } report: {
      reports.append($0)
    }
    #expect(pages.failed && reports.isEmpty)
    pages.retry()
    #expect(!pages.failed)
    let bytes = try png()
    await pages.load(pages.request) { index in
      #expect(index == 100)
      return bytes
    } report: {
      reports.append($0)
    }
    #expect(reports == [100])
    #expect(pages.image?.width == 6 && pages.image?.height == 8)
    pages.show(101)
    #expect(pages.image == nil)
  }

  @Test func supersededResponsesCannotReplaceTheCurrentPageOrAdvanceProgress() async throws {
    let pages = LocalComicPages(total: 3, start: 0)
    let bytes = try png()
    var reports: [Int] = []
    await pages.load(pages.request) { _ in
      pages.show(1)
      return bytes
    } report: {
      reports.append($0)
    }
    await pages.load(pages.request) { _ in
      pages.show(2)
      throw URLError(.timedOut)
    } report: {
      reports.append($0)
    }
    #expect(pages.image == nil && !pages.failed && reports.isEmpty)
    #expect(pages.index == 2)
  }

  @Test func cancellationLeavesNoFailedPageOrProgressToRetry() async throws {
    let pages = LocalComicPages(total: 3, start: 2)
    let bytes = try png()
    let task = Task { @MainActor in
      await pages.load(pages.request) { _ in
        withUnsafeCurrentTask { $0?.cancel() }
        return bytes
      } report: { _ in
        Issue.record("A cancelled request must not update progress")
      }
    }
    await task.value
    #expect(pages.image == nil && !pages.failed)
  }

  private func png() throws -> Data {
    let context = try #require(
      CGContext(
        data: nil, width: 6, height: 8, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    let image = try #require(context.makeImage())
    let bytes = NSMutableData()
    let output = try #require(
      CGImageDestinationCreateWithData(bytes, "public.png" as CFString, 1, nil))
    CGImageDestinationAddImage(output, image, nil)
    try #require(CGImageDestinationFinalize(output))
    return bytes as Data
  }
}
