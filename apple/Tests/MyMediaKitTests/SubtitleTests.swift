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
  let mime = "application/x-mymedia-ass-png"
  let ass = try SubtitleWindow.decode(full, mime: mime, start: 12)
  #expect(ass.fps == 8 && ass.frames.count == 128)
  #expect(ass.image(at: 27.99)?.width == 1)
  #expect(ass.image(at: 28) == nil)
  let pgs = try SubtitleWindow.decode(png, mime: "application/octet-stream", start: 0)
  #expect(pgs.fps == 2 && pgs.frames == [png])
  #expect(throws: URLError.self) { try SubtitleWindow.decode(png, mime: mime, start: 0) }
  #expect(throws: URLError.self) { try SubtitleWindow.decode(png, mime: nil, start: 0) }
  #expect(throws: URLError.self) { try SubtitleWindow.splitPNG(full + png, limit: 128) }
  #expect(throws: URLError.self) { try SubtitleWindow.splitPNG(png.dropLast()) }
  #expect(throws: URLError.self) {
    try SubtitleWindow.splitPNG(Array(repeating: png, count: 33).reduce(Data(), +))
  }
}

@Test func webVTTKeepsLineBreaksButDropsTheFinalRecordTerminator() throws {
  let data = Data("WEBVTT\r\n\r\n00:01.000 --> 00:04.000\r\n上\r\n下\r\n".utf8)
  let window = try SubtitleWindow.decode(data, mime: "text/vtt", start: 12)
  #expect(window.text(at: 14) == "上\n下")
}
