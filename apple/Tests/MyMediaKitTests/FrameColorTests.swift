import AVFoundation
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
        "-tag:v", "hvc1", "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", format,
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

  @MainActor private func checkPlayback(_ sample: DecoderSample) async throws {
    let url = URL.temporaryDirectory.appending(path: UUID().uuidString + ".mp4")
    defer { try? FileManager.default.removeItem(at: url) }
    try sample.encode(url)
    let first = try #require(await LocalPreview.shared.frame(url, at: 0))
    let last = try #require(await LocalPreview.shared.frame(url, at: 2))
    #expect(first.width == last.width && first.width > 0)
    let item = AVPlayerItem(url: url)
    let player = AVPlayer(playerItem: item)
    player.isMuted = true
    defer { player.replaceCurrentItem(with: nil) }
    player.play()
    for _ in 0..<300 {
      if item.status == .failed || player.currentTime().seconds > 0.1 { break }
      try await Task.sleep(for: .milliseconds(30))
    }
    try #require(player.currentTime().seconds > 0.1, "\(sample.name) failed to start")
    player.pause()
    let moved = await player.seek(
      to: CMTime(seconds: 2, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero
    )
    #expect(moved && abs(player.currentTime().seconds - 2) < 0.15)
    print("AVPlayer", sample.name, "seek", player.currentTime().seconds)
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
