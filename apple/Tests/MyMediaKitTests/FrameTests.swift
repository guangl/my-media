import CoreGraphics
import Foundation
import Testing
import UniformTypeIdentifiers

@testable import MyMediaKit

@Test @MainActor func imageFormatsAndStripLimits() async throws {
  let context = try #require(
    CGContext(
      data: nil, width: 320, height: 180, bitsPerComponent: 8,
      bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
  context.setFillColor(CGColor(gray: 0.5, alpha: 1))
  context.fill(CGRect(x: 0, y: 0, width: 320, height: 180))
  let frame = try #require(context.makeImage())
  let album = CaptureAlbum()
  for format in CapturedFrame.readableContentTypes {
    let data = try await FrameCapture.encode(frame, type: format)
    let decoded = try FrameCapture.decode(data)
    #expect(decoded.width == 320 && decoded.height == 180)
    try album.append(.init(data: data, name: "测试", type: format))
  }
  await album.stitch()
  let last = try #require(album.frames.last)
  let strip = try FrameCapture.decode(last.data)
  #expect(strip.width == 320 && strip.height == 270)
  #expect(last.name == "测试-台词")
  #expect(FrameCapture.name("剧集/一:二", time: 63.5) == "剧集-一-二-0-01-03-500")
  #expect(FrameCapture.milliseconds(.nan) == 0)
  #expect(throws: URLError.self) { try FrameCapture.decode(Data()) }
  await #expect(throws: CocoaError.self) { try await FrameCapture.compose([frame, strip]) }
  while album.frames.count < 12 { try album.append(last) }
  #expect(throws: CocoaError.self) { try album.append(last) }
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_ALT"] != nil))
@MainActor func capturesOriginalWithAndWithoutCaptions() async throws {
  let env = ProcessInfo.processInfo.environment
  let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
  let model = PlayerModel(client: client)
  defer { model.close() }
  var clip = Clip()
  clip.id = try #require(env["MYMEDIA_ALT"])
  await model.open(clip, preload: true)
  let info = try #require(model.info)
  let url = try client.mediaURL(info)
  let album = model.album
  try await album.capture(url, title: "预览", time: 2, subtitle: "no")
  album.captions = true
  await #expect(throws: URLError.self) {
    try await album.capture(url, title: "预览", time: 2, subtitle: "auto")
  }
  try await album.capture(url, title: "预览", time: 2, subtitle: "1")
  try #require(album.frames.count == 2)
  #expect(album.frames[0].data != album.frames[1].data)
  let frame = try FrameCapture.decode(album.frames[1].data)
  #expect(frame.width == 320 && frame.height == 180)
  album.captions = false
  album.delay = 5
  album.start(model, title: "取消", timed: true)
  album.stop()
  for _ in 0..<100 where album.busy { try await Task.sleep(for: .milliseconds(10)) }
  #expect(!album.busy && album.frames.count == 2)
  model.current = 3
  album.start(model, title: "单张")
  for _ in 0..<100 where album.busy { try await Task.sleep(for: .milliseconds(50)) }
  #expect(album.frames.count == 3)
}
