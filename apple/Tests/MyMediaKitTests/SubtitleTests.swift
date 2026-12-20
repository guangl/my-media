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

@Test @MainActor func subtitleDelayMovesCueWithoutChangingPlaybackPosition() {
  let model = PlayerModel(client: PlaybackClient(address: ""), downloads: nil)
  let window = SubtitleWindow(
    start: 12, cues: [.init(range: 0..<1, text: "字幕")], frames: [])
  model.current = 13
  model.subtitleDelay = 500
  #expect(window.text(at: model.subtitleTime) == "字幕")
  #expect(model.current == 13)
  model.current = 11.5
  model.subtitleDelay = -500
  #expect(window.text(at: model.subtitleTime) == "字幕")
  model.subtitleDelay = 0
  #expect(window.text(at: model.subtitleTime).isEmpty)
}

@Test @MainActor func onlineSidecarSelectionSurvivesReorderingAndDoesNotMixWithEmbeddedTracks()
  throws
{
  let client = PlaybackClient(address: "http://127.0.0.1:8787")
  var info = SessionInfo()
  info.url = "/play/abc/original"
  info.sidecars = ["中文.srt", "英文.ass"]
  #expect(info.hasSubtitles)
  let key = info.sidecarKey(0)
  #expect(info.onlineIndex("1") == nil)
  #expect(info.onlineIndex(key) == 0)
  let model = PlayerModel(client: client, downloads: nil)
  model.info = info
  model.track("sid", value: key)
  #expect(model.externalSubtitle(model.subtitle))
  model.track("sid", value: "no")
  #expect(!model.externalSubtitle(model.subtitle))
  info.subtitle = key
  info.sidecars.reverse()
  #expect(info.selectedSubtitle() == key)
  #expect(info.onlineIndex(key) == 1)
  #expect(
    try info.sidecarURL(1, client: client).absoluteString
      == "http://127.0.0.1:8787/play/abc/sidecar-1")
  #expect(throws: URLError.self) { try info.sidecarURL(2, client: client) }
  info.sidecars.append("中文.srt")
  #expect(info.onlineIndex(info.sidecarKey(2)) == 2)
  info.sidecars.removeLast(2)
  #expect(info.selectedSubtitle() == "auto")
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_ITEM"] != nil))
func livePlaybackOnlineSidecar() async throws {
  let env = ProcessInfo.processInfo.environment
  let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
  let item = try #require(env["MYMEDIA_ITEM"])
  let info = try await client.start(item, engine: "apple", mode: "direct")
  do {
    let window = try await info.loadSidecar(0, client: client)
    #expect(window.text(at: 2) == "字幕测试")
  } catch {
    await client.close(info.session)
    throw error
  }
  await client.close(info.session)
}

#if os(macOS)

  // One opaque rectangle at the centre of a 320 × 180 black frame.
  private func writeBitmapCaptions(in directory: URL) throws {
    var pgs = Data()
    func segment(_ type: UInt8, _ payload: [UInt8]) {
      // PG header, PTS 90000 (1 s), DTS 0, type and payload length.
      pgs += [80, 71, 0, 1, 95, 144, 0, 0, 0, 0, type, 0, UInt8(payload.count)]
      pgs += payload
    }
    segment(22, [1, 64, 0, 180, 16, 0, 0, 128, 0, 0, 1, 0, 0, 0, 0, 0, 128, 0, 74])
    segment(23, [1, 0, 0, 128, 0, 74, 0, 64, 0, 32])
    segment(20, [0, 0, 1, 235, 128, 128, 255])
    let pixels: [UInt8] = Array(repeating: [0, 192, 64, 1, 0, 0], count: 32).flatMap { $0 }
    segment(21, [0, 0, 0, 192, 0, 0, 196, 0, 64, 0, 32] + pixels)
    segment(128, [])
    try pgs.write(to: directory.appending(path: "square.sup"))

    // DVD private stream, two interlaced fields, display commands and padding.
    var packet = Data([
      0, 0, 1, 186, 68, 0, 4, 0, 4, 1, 134, 102, 207, 248, 0, 0,
      1, 187, 0, 9, 195, 51, 103, 0, 32, 255, 189, 192, 128, 0, 0, 1,
      189, 0, 111, 128, 129, 9, 33, 0, 3, 95, 145, 16, 96, 16, 255, 32,
      0, 98, 0, 68,
    ])
    for _ in 0..<32 { packet += [0, 1] }
    packet += [
      0, 0, 0, 92, 3, 0, 112, 4, 0, 240, 5, 8, 0, 191, 4, 160,
      105, 6, 0, 4, 0, 36, 1, 255, 255, 255, 0, 92, 2, 255, 0, 0, 1, 190, 7, 104,
    ]
    packet += Data(repeating: 255, count: 2048 - packet.count)
    try packet.write(to: directory.appending(path: "square.sub"))
    let palette = Array(repeating: "ffffff", count: 16).joined(separator: ", ")
    let index = """
      # VobSub index file, v7 (do not modify this line!)
      size: 320x180
      palette: \(palette)
      id: en, index: 0
      timestamp: 00:00:01:000, filepos: 000000000

      """
    try Data(index.utf8).write(to: directory.appending(path: "square.idx"))
  }

  @Test func nativeBitmapTimelineHandlesSeekingAndTruncatedFiles() throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: directory) }
    try writeBitmapCaptions(in: directory)
    for ext in ["sup", "idx"] {
      let file = directory.appending(path: "square." + ext)
      let pair = ext == "idx" ? directory.appending(path: "square.sub") : nil
      var captions = try BitmapCaptions(file: file, pair: pair)
      #expect((captions.frame(at: 0.5)) == nil)
      let decoded = captions.frame(at: 2)
      let frame = try #require(decoded)
      #expect(frame.width == 320 && frame.height == 180)
      let raw = try #require(frame.dataProvider?.data)
      let pixels = try #require(CFDataGetBytePtr(raw))
      #expect(pixels[90 * frame.bytesPerRow + 160 * 4 + 3] == 255)
      #expect(pixels[3] == 0)
      #expect((captions.frame(at: 0.5)) == nil)
      #expect((captions.frame(at: 2)) != nil)
      try Data([0, 1]).write(to: pair ?? file)
      #expect(throws: URLError.self) { try BitmapCaptions(file: file, pair: pair) }
      #expect(SubtitleWindow.supports("subtitle · " + ext + " square." + ext))
    }
  }

#endif

@Test func embeddedTextTracksUseSubtitleIndexesAndRespectDialogueGaps() throws {
  var info = SessionInfo()
  info.tracks = ["video · hevc", "audio · aac jpn", "subtitle · subrip chi", "subtitle · ass chi"]
  #expect(info.plainSubtitle("1"))
  for value in ["auto", "no", "0", "2", "3", "external-0"] {
    #expect(!info.plainSubtitle(value))
  }
  let data = Data("WEBVTT\n\n00:03.891 --> 00:05.968\n第一句\n\n00:08.530 --> 00:09.806\n第二句\n".utf8)
  let window = try SubtitleWindow.decode(data, mime: "text/vtt", start: 48)
  #expect(window.text(at: 52) == "第一句")
  #expect(window.text(at: 54).isEmpty)
  #expect(window.text(at: 57) == "第二句")
}

@Test func styledCaptionsFollowScriptCoordinatesAcrossSeeks() throws {
  let raw = #"""
    [Script Info]
    PlayResX: 320
    PlayResY: 180
    [V4+ Styles]
    Format: Name, Fontsize, PrimaryColour, Alignment
    Style: Default,26,&H000000FF,5
    [Events]
    Dialogue: 0,0:00:01.00,0:00:09.00,Default,,0,0,0,,{\an5\b1\move(60,90,260,90)}测试 ABC
    """#
  let window = try OfflinePlayback.decode(Data(raw.utf8), name: "movie.ass")
  let cue = try #require(window.cues.first)
  let style = try #require(cue.style)
  #expect(cue.text == "测试 ABC" && style.bold && style.color == 255 && style.size == 26)
  #expect(style.point(at: 7, duration: 8).x == 235)
  #expect(style.point(at: 1, duration: 8).x == 85)
  #expect(window.text(at: 9).isEmpty)
}
