import Foundation
import Testing

@testable import MyMediaKit

@Test func subtitleWindowsUseMediaTimeAndIncludeSimultaneousLines() throws {
  let cues = SubtitleWindow.parse(
    """
    WEBVTT

    00:04.180 --> 00:06.440
    <i>中文</i>

    00:00:04.180 --> 00:00:06.440
    Second &amp; third
    """)
  let window = SubtitleWindow(start: 288, cues: cues, frames: [])
  #expect(window.text(at: 292).isEmpty)
  #expect(window.text(at: 293) == "中文\nSecond & third")
  #expect(window.text(at: 295).isEmpty)
  #expect(SubtitleWindow.supports("subtitle · ass chi"))
  #expect(SubtitleWindow.supports("subtitle · hdmv_pgs_subtitle chi"))
  #expect(!SubtitleWindow.supports("subtitle · unknown"))
}

@Test func subtitleImagesAreBoundedAndTimeIndexed() throws {
  let png = try #require(
    Data(
      base64Encoded:
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    ))
  let frames = try SubtitleWindow.splitPNG(png + png)
  #expect(frames.count == 2)
  let window = SubtitleWindow(start: 12, cues: [], frames: frames)
  #expect(window.image(at: 11.9) == nil)
  #expect(window.image(at: 12.6)?.width == 1)
  #expect(window.image(at: 13) == nil)
  let animated = SubtitleWindow(start: 12, cues: [], frames: frames, fps: 8)
  #expect(animated.image(at: 12.125)?.width == 1)
  #expect(animated.image(at: 12.25) == nil)
  let full = Array(repeating: png, count: 128).reduce(Data(), +)
  #expect(try SubtitleWindow.splitPNG(full, limit: 128).count == 128)
  #expect(throws: URLError.self) { try SubtitleWindow.splitPNG(full + png, limit: 128) }
  #expect(throws: URLError.self) { try SubtitleWindow.splitPNG(png.dropLast()) }
  #expect(throws: URLError.self) {
    try SubtitleWindow.splitPNG(Array(repeating: png, count: 33).reduce(Data(), +))
  }
}
