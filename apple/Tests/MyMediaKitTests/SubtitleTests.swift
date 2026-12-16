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
  private let squareASS = """
    [Script Info]
    ScriptType: v4.00+
    PlayResX: 320
    PlayResY: 180
    [Events]
    Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
    Dialogue: 0,0:00:01.00,0:00:14.00,Default,,0,0,0,,{\\an7\\pos(128,74)\\p1}m 0 0 l 64 0 64 32 0 32
    """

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

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"] != nil))
  @MainActor func renderExternalCaptions() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"])
    let mpv = try #require(MPV(muted: true))
    let model = PlayerModel(client: PlaybackClient(address: "file:///invalid"), downloads: nil)
    model.mpv = mpv
    var info = SessionInfo()
    info.sidecars = ["square.sup", "square.idx", "square.ass"]
    model.info = info
    try mpv.load(URL(fileURLWithPath: path), start: 2)
    for _ in 0..<200 where mpv.number("time-pos") < 1 {
      _ = mpv.frame()
      try await Task.sleep(for: .milliseconds(20))
    }
    try #require(mpv.number("time-pos") >= 1)
    for index in info.sidecars.indices {
      let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
      defer { try? FileManager.default.removeItem(at: directory) }
      try writeBitmapCaptions(in: directory)
      try Data(squareASS.utf8).write(to: directory.appending(path: "square.ass"))
      let name = info.sidecars[index]
      let key = info.sidecarKey(index)
      model.track("sid", value: key)
      try mpv.addCaption(directory.appending(path: name), directory: directory)
      model.track("sid", value: key)
      for delay: Int? in [0, 20_000, 0, nil] {
        if let delay { model.subtitleDelay = delay } else { model.track("sid", value: "no") }
        let visible = delay == 0
        var matched = false
        for _ in 0..<100 {
          try await Task.sleep(for: .milliseconds(20))
          guard let frame = mpv.frame(), let data = frame.dataProvider?.data,
            let bytes = CFDataGetBytePtr(data)
          else { continue }
          let centre = bytes[frame.bytesPerRow * (frame.height / 2) + frame.width * 2]
          if visible ? centre > 180 : centre < 20 {
            matched = true
            break
          }
        }
        try #require(matched, "\(name) visible=\(visible)")
      }
    }
  }
#endif

#if os(macOS)
  @Test(
    .enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"] != nil),
    arguments: [true, false])
  @MainActor func movingAssTextChangesSidesAndDisappears(paused: Bool) async throws {
    let path = try #require(ProcessInfo.processInfo.environment["MYMEDIA_BLACK_CLIP"])
    let player = try #require(MPV(muted: true))
    let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: folder) }
    let file = folder.appending(path: "motion.ass")
    let script = """
      [Script Info]
      ScriptType: v4.00+
      PlayResX: 320
      PlayResY: 180
      [Events]
      Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
      Dialogue: 0,0:00:01.00,0:00:09.00,Default,,0,0,0,,{\\an5\\fnPingFang SC\\fs18\\move(60,90,260,90)}测试 ABC
      """
    try Data(script.utf8).write(to: file)
    player.set("pause", "yes")
    try player.load(URL(filePath: path), start: 0)
    for _ in 0..<200 where player.number("time-pos") < 0 {
      _ = player.frame()
      try await Task.sleep(for: .milliseconds(20))
    }
    try player.addCaption(file, directory: folder)
    if !paused { player.set("pause", "no") }
    for time in (paused ? [2, 8, 2, 8, 10] : [2, 8, 10]) {
      player.seek(Double(time))
      var matched = false
      for _ in 0..<200 {
        try await Task.sleep(for: .milliseconds(10))
        guard let frame = player.frame(), abs(player.number("time-pos") - Double(time)) < 0.6,
          let data = frame.dataProvider?.data, let bytes = CFDataGetBytePtr(data)
        else { continue }
        var count = [0, 0]
        for row in stride(from: 0, to: frame.height, by: 4) {
          for column in stride(from: 0, to: frame.width, by: 4)
          where bytes[row * frame.bytesPerRow + column * 4] > 150 {
            count[column * 2 / frame.width] += 1
          }
        }
        matched =
          (time == 2 && count[0] > 30 && count[1] == 0)
          || (time == 8 && count[0] == 0 && count[1] > 30) || (time == 10 && count == [0, 0])
        if matched { break }
      }
      try #require(matched, "Missing expected text position at \(time)s")
      if paused {
        #expect(player.text("pause") == "yes")
        #expect(abs(player.number("time-pos") - Double(time)) < 0.01)
      }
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
