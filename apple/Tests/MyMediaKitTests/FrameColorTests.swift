#if os(macOS)
  import CoreGraphics
  import Foundation
  import Testing

  @testable import MyMediaKit

  @Test func carriesTransferAndHeadroomIntoRenderedFrames() throws {
    for (primary, transfer, expected, isHDR) in [
      ("bt.2020", "pq", CGColorSpace.itur_2100_PQ, true),
      ("bt.2020", "hlg", CGColorSpace.itur_2100_HLG, true),
      ("bt.709", "bt.1886", CGColorSpace.itur_709, false),
      ("unknown", "pq", CGColorSpace.sRGB, false),
    ] {
      let color = FrameColor(primaries: primary, transfer: transfer)
      #expect(color.hdr == isHDR)
      #expect(color.name == expected)
      let source = try #require(CGDataProvider(data: Data(repeating: 128, count: 256) as CFData))
      let space = try #require(CGColorSpace(name: color.name))
      let image = try #require(
        CGImage(
          width: 8, height: 8, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: 32, space: space,
          bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
          provider: source, decode: nil, shouldInterpolate: true, intent: .defaultIntent))
      let result = color.mapped(image)
      #expect(result.colorSpace?.name == expected)
      if isHDR {
        #expect(result.contentHeadroom > 1)
        #expect(color.mapped(image, peak: 3.25).contentHeadroom == 3.25)
      }
    }
  }
#endif
