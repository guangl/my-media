import CoreGraphics
import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)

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

@Test @MainActor func playbackRoutingPreservesDynamicMetadataAndAllowsSoftware() {
  var video = Clip()
  video.path = "movie.mp4"
  video.technical = "hevc · Dolby Vision"
  #expect(PlayerModel.useSystem(video, mode: "auto", software: false))
  #expect(!PlayerModel.useSystem(video, mode: "auto", software: true))
  video.path = "movie.mkv"
  video.technical = "hevc · HDR10+"
  #expect(PlayerModel.useSystem(video, mode: "auto", software: false))
  #expect(!PlayerModel.useSystem(video, mode: "auto", software: false, local: true))
  video.technical = "vp9"
  #expect(!PlayerModel.useSystem(video, mode: "auto", software: false))
}

#if os(macOS)
  @Test @MainActor func rendersMoreThanEightBitsFromHighDepthRamp() async throws {
    guard let engine = MPV(muted: true) else { return }
    let file = URL.temporaryDirectory.appending(path: UUID().uuidString + ".mkv")
    defer { try? FileManager.default.removeItem(at: file) }
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/bin/env")
    command.arguments = [
      "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
      "nullsrc=s=1024x64:d=2,format=yuv444p12le,geq=lum='256+3*X':cb=2048:cr=2048", "-c:v", "ffv1",
      file.path,
    ]
    try command.run()
    command.waitUntilExit()
    if command.terminationStatus == 127 { return }
    try #require(command.terminationStatus == 0)
    engine.set("hwdec", "no")
    try engine.load(file, start: 0)
    var levels = 0
    for _ in 0..<100 {
      try await Task.sleep(for: .milliseconds(25))
      guard let image = engine.frame(view: CGSize(width: 1024, height: 64)),
        image.bitsPerComponent == 16,
        let data = image.dataProvider?.data, let bytes = CFDataGetBytePtr(data)
      else { continue }
      let start = image.bytesPerRow * (image.height / 2)
      let samples = (0..<image.width).map { column -> Int in
        let offset = start + 8 * column
        return Int(bytes[offset]) + 256 * Int(bytes[offset + 1])
      }
      levels = Set(samples).count
      if levels > 256 { break }
    }
    #expect(levels > 256)
  }
#endif
