import CoreGraphics
import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)

  @Test @MainActor func matchesOnlyIntegralCadences() {
    #expect(CinemaDisplay.cadenceError(120, fps: 24) == 0)
    #expect(CinemaDisplay.cadenceError(60, fps: 24) > 1)
    #expect(CinemaDisplay.cadenceError(60, fps: 0).isInfinite)
    #expect(CinemaDisplay.cadenceError(119.88, fps: 23.976) < 0.01)
  }

  @Test @MainActor func separatesChromaLayoutFromBitDepth() {
    for format in ["nv12", "nv16", "yuv420p"] {
      #expect(!MPV.needsWidePixels(format: format, transfer: "bt.1886"))
    }
    for format in ["p010", "yuv420p12le", "yuv444p16le"] {
      #expect(MPV.needsWidePixels(format: format, transfer: nil))
    }
    #expect(MPV.needsWidePixels(format: "nv12", transfer: "pq"))
  }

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

  private struct DecoderSample {
    let name: String
    let size: String
    let format: String
    let transfer: String
    let audio: String
    let channels: Int

    func encode(_ url: URL) throws {
      let encoder = Process()
      encoder.executableURL = URL(fileURLWithPath: "/usr/bin/env")
      let colour = transfer == "bt709" ? "bt709" : "bt2020"
      let matrix = colour == "bt709" ? colour : "bt2020nc"
      let tones = (0..<channels).map { "0.02*sin(2*PI*\(180 + $0 * 50)*t)" }.joined(separator: "|")
      encoder.arguments = [
        "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
        "color=red:s=\(size):r=4:d=3,drawbox=c=blue:t=fill:enable='gte(t,1.5)',format=\(format)"
          + ",setparams=color_primaries=\(colour):color_trc=\(transfer):colorspace=\(matrix)",
        "-f", "lavfi", "-i", "aevalsrc=\(tones):s=48000:d=3:c=\(channels - 1).1",
        "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", format,
        "-x265-params",
        "pools=2:frame-threads=1:log-level=error:keyint=4:bframes=0"
          + ":colorprim=\(colour):transfer=\(transfer):colormatrix=\(matrix)",
        "-color_primaries", colour, "-color_trc", transfer, "-colorspace", matrix,
        "-c:a", audio, url.path,
      ]
      try encoder.run()
      encoder.waitUntilExit()
      try #require(encoder.terminationStatus == 0)
      let probe = Process()
      probe.executableURL = encoder.executableURL
      probe.arguments = [
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
        "stream=pix_fmt,color_transfer,color_primaries", "-of", "default=nw=1", url.path,
      ]
      let output = Pipe()
      probe.standardOutput = output
      try probe.run()
      let bytes = output.fileHandleForReading.readDataToEndOfFile()
      probe.waitUntilExit()
      try #require(probe.terminationStatus == 0)
      let text = try #require(String(data: bytes, encoding: .utf8))
      let fields = Set(text.components(separatedBy: "\n"))
      try #require(fields.contains("pix_fmt=\(format)"))
      try #require(fields.contains("color_transfer=\(transfer)"))
      try #require(fields.contains("color_primaries=\(colour)"))
    }
  }

  @MainActor private func decodedFrame(_ player: MPV, red: Bool) async throws -> CGImage {
    for _ in 0..<1000 {
      try await Task.sleep(for: .milliseconds(10))
      guard let image = player.frame(), let data = image.dataProvider?.data,
        let bytes = CFDataGetBytePtr(data)
      else { continue }
      // The renderer returns either RGB0 or little-endian RGBA64. Compare
      // the high bytes of red and blue at the same pixel for both formats.
      let stride = image.bitsPerComponent / 8
      let centre =
        image.bytesPerRow * (image.height / 2) + image.width / 2 * 4 * stride + stride - 1
      let difference = Int(bytes[centre]) - Int(bytes[centre + 2 * stride])
      if red ? difference > 60 : difference < -60 { return image }
    }
    throw URLError(.timedOut)
  }

  @MainActor private func checkPlayback(_ sample: DecoderSample) async throws {
    let url = URL.temporaryDirectory.appending(path: UUID().uuidString + ".mkv")
    defer { try? FileManager.default.removeItem(at: url) }
    try sample.encode(url)
    let player = try #require(MPV(muted: true))
    player.set("audio-channels", "auto")
    player.set("pause", "yes")
    let started = ContinuousClock.now
    try player.load(url, start: 0)
    let frame = try await decodedFrame(player, red: true)
    let first = started.duration(to: .now)
    let seek = ContinuousClock.now
    player.seek(2)
    let after = try await decodedFrame(player, red: false)
    let recovery = seek.duration(to: .now)
    let keys = [
      "video-codec", "video-params/pixelformat", "video-params/w", "video-params/h",
      "video-out-params/primaries", "video-out-params/gamma", "hwdec-current",
      "audio-codec-name", "audio-params/channel-count", "audio-out-params/channel-count",
      "audio-out-params/samplerate", "current-ao", "time-pos",
    ]
    let report = keys.map { "\($0)=\(player.text($0) ?? "-")" }.joined(separator: " ")
    print("\(sample.name) first=\(first) seek=\(recovery) \(report)")
    print(
      "CGImage \(frame.width)x\(frame.height)x\(frame.bitsPerComponent) headroom=\(frame.contentHeadroom)"
    )
    #expect(frame.width == 1280 && frame.height == 720)
    #expect(after.width == frame.width && after.height == frame.height)
    let width = try #require(player.text("video-params/w"))
    let height = try #require(player.text("video-params/h"))
    #expect(width + "x" + height == sample.size)
    #expect(player.text("audio-codec-name") == sample.audio)
    #expect(abs(player.number("time-pos") - 2) < 0.26)
    #expect(player.text("current-ao") == "null")
    #expect(player.number("audio-params/channel-count") == Double(sample.channels))
    #expect(player.number("audio-out-params/channel-count") == Double(sample.channels))
    #expect(player.number("audio-out-params/samplerate") == 48000)
    player.set("speed", "2")
    player.set("pause", "no")
    for _ in 0..<200 where player.number("time-pos") < 2.5 {
      _ = player.frame()
      try await Task.sleep(for: .milliseconds(10))
    }
    #expect(player.number("speed") == 2 && player.number("time-pos") >= 2.5)
    if sample.transfer != "bt709" {
      let space =
        sample.transfer == "smpte2084" ? CGColorSpace.itur_2100_PQ : CGColorSpace.itur_2100_HLG
      #expect(after.colorSpace?.name == space)
      #expect(after.contentHeadroom > 1)
    }
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_DECODE_MATRIX"] == "1"))
  @MainActor func decodeHEVCAndSeekWithoutAudioDevice() async throws {
    for sample in [
      DecoderSample(
        name: "4K", size: "3840x2160", format: "yuv420p10le", transfer: "bt709", audio: "ac3",
        channels: 6),
      DecoderSample(
        name: "8K", size: "7680x4320", format: "yuv420p", transfer: "bt709", audio: "ac3",
        channels: 6),
      DecoderSample(
        name: "12bit", size: "640x360", format: "yuv420p12le", transfer: "bt709", audio: "flac",
        channels: 8),
      DecoderSample(
        name: "PQ", size: "1920x1080", format: "yuv420p10le", transfer: "smpte2084", audio: "ac3",
        channels: 6),
      DecoderSample(
        name: "HLG", size: "1920x1080", format: "yuv420p10le", transfer: "arib-std-b67",
        audio: "flac", channels: 8),
    ] {
      try await checkPlayback(sample)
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
