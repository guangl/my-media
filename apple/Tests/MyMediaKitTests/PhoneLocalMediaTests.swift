#if os(iOS)
  import AVFoundation
  import Foundation
  import Observation
  import SwiftUI
  import Testing
  import UIKit

  @testable import MyMediaKit

  @MainActor @Observable
  private final class PhoneReadingProbe {
    var phase = ScenePhase.active
    var reports: [LocalMediaPosition] = []
  }

  private struct PhoneReadingHost<Content: View>: View {
    let probe: PhoneReadingProbe
    let content: Content

    var body: some View {
      content
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.white)
        .environment(\.colorScheme, .light)
        .environment(\.scenePhase, probe.phase)
    }
  }

  @MainActor @Suite(.serialized)
  struct PhoneLocalMediaTests {
    private let size = CGSize(width: 390, height: 844)

    private func mount(
      _ content: some View, probe: PhoneReadingProbe, name: String, music: Bool = false
    ) async throws {
      let host = UIHostingController(rootView: PhoneReadingHost(probe: probe, content: content))
      host.safeAreaRegions = []
      let window = UIWindow(frame: CGRect(origin: .zero, size: size))
      window.rootViewController = host
      window.isHidden = false
      defer {
        window.isHidden = true
        window.rootViewController = nil
      }
      window.layoutIfNeeded()
      for _ in 0..<100 {
        host.view.layoutIfNeeded()
        if !probe.reports.isEmpty { break }
        // A paused player does not checkpoint its initial seek. Request a
        // checkpoint through the view's scene lifecycle without starting audio.
        if music { probe.phase = probe.phase == .active ? .background : .active }
        try await Task.sleep(for: .milliseconds(100))
      }
      probe.phase = .active
      try await Task.sleep(for: .milliseconds(120))
      host.view.layoutIfNeeded()
      let format = UIGraphicsImageRendererFormat()
      format.preferredRange = .standard
      format.scale = 1
      let image = UIGraphicsImageRenderer(size: size, format: format).image { renderer in
        host.view.layer.render(in: renderer.cgContext)
      }
      Attachment.record(try #require(image.pngData()), named: "iPhone-\(name).png")
      try #require(!probe.reports.isEmpty)
      #expect(host.view.bounds.size == size)
      // A mounted canvas with only a loading spinner or a blank viewport is
      // insufficient. Expect visible marks across both the content and controls.
      let bitmap = try #require(image.cgImage)
      let pixels = try #require(bitmap.dataProvider?.data) as Data
      try #require(bitmap.bitsPerPixel == 32)
      for range in [60..<370, 400..<838] {
        let rows = range.filter { row in
          (8..<382).contains { column in pixels[row * bitmap.bytesPerRow + column * 4 + 1] < 150 }
        }
        #expect(rows.count > 12)
      }
    }

    @Test func comicShowsTheSelectedPage() async throws {
      let probe = PhoneReadingProbe()
      let pageSize = CGSize(width: 320, height: 460)
      let page = UIGraphicsImageRenderer(size: pageSize).pngData { renderer in
        let canvas = renderer.cgContext
        canvas.setFillColor(UIColor.white.cgColor)
        canvas.fill(CGRect(x: 0, y: 0, width: 320, height: 460))
        for top in [CGFloat(12), 235] {
          canvas.setFillColor(UIColor(red: 0.12, green: 0.24, blue: 0.38, alpha: 1).cgColor)
          canvas.fill(CGRect(x: 12, y: top, width: 296, height: 212))
          canvas.setFillColor(UIColor(red: 1, green: 0.82, blue: 0.48, alpha: 1).cgColor)
          canvas.fillEllipse(
            in: CGRect(x: top == 12 ? 220 : 42, y: top + 28, width: 60, height: 60))
          for building in 0..<8 {
            let height = CGFloat(48 + (building * 27) % 70)
            let left = CGFloat(12 + 37 * building)
            canvas.setFillColor(UIColor.black.cgColor)
            canvas.fill(CGRect(x: left, y: top + 212 - height, width: 37, height: height))
            canvas.setFillColor(UIColor.systemYellow.cgColor)
            canvas.fill(CGRect(x: left + 8, y: top + 224 - height, width: 8, height: 10))
          }
        }
      }
      let start = LocalMediaPosition(index: 7)
      let context = LocalMediaContext(
        item: try Clip(jsonUTF8Bytes: Data(#"{"id":"harbor","title":"港湾月色"}"#.utf8)),
        units: [], total: 24, start: start, audioURL: URL(filePath: "/unused"),
        page: { index in
          #expect(index == 7)
          return page
        }, chapter: { _ in throw URLError(.unsupportedURL) },
        report: { probe.reports.append($0) }, autoPlay: false, previousFile: nil, nextFile: nil)
      try await mount(LocalComicReader(context: context), probe: probe, name: "comic")
      #expect(probe.reports == [start])
    }

    @Test func novelRestoresTheSelectedChapterAndOffset() async throws {
      let probe = PhoneReadingProbe()
      let units = try [#"{"title":"第一章 渡口"}"#, #"{"title":"第二章 北岸"}"#].map {
        try LocalMediaDirectory.Unit(jsonUTF8Bytes: Data($0.utf8))
      }
      let start = LocalMediaPosition(index: 1, fraction: 0.35)
      let context = LocalMediaContext(
        item: try Clip(jsonUTF8Bytes: Data(#"{"id":"letter","title":"北岸来信"}"#.utf8)),
        units: units, total: units.count, start: start, audioURL: URL(filePath: "/unused"),
        page: { _ in throw URLError(.unsupportedURL) },
        chapter: { index in
          #expect(index == 1)
          return """
            第二章 北岸

            　　雾散时，北岸的红屋顶露了出来。石阶上站着一个穿蓝雨衣的人，他手里举着一封信。

            　　船还没靠稳，他就喊出了我的名字。我认出了那声音。小时候，每次放学遇见涨潮，都是他撑船来接我。

            　　“爷爷，您怎么知道我今天回来？”

            　　他笑着把信递过来。信封上的邮戳已经很淡，日期却还看得分明。那是十一年前的今天。

            　　我拆开信，里面夹着一张小小的渡船票。背面是我用铅笔写下的几个歪歪扭扭的字。

            　　“等我长大了，换我来接您。”

            　　码头上，卖早饭的摊子刚刚支起来。蒸笼里冒出的白气被风吹到水面上，很快就散了。

            　　我把船票放进口袋，接过他手里的伞。我们沿着湿漉漉的石阶，慢慢向岸上走去。
            """
        },
        report: { probe.reports.append($0) }, autoPlay: false, previousFile: nil, nextFile: nil)
      try await mount(LocalNovelReader(context: context), probe: probe, name: "novel")
      #expect(probe.reports == [start])
    }

    @Test func musicSeeksWithinTheSelectedCueWithoutAutoplay() async throws {
      let url = FileManager.default.temporaryDirectory
        .appending(path: UUID().uuidString + ".wav")
      defer { try? FileManager.default.removeItem(at: url) }
      let format = try #require(
        AVAudioFormat(
          commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true))
      let silence = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 192_000))
      silence.frameLength = silence.frameCapacity
      let samples = try #require(silence.int16ChannelData)
      samples[0].update(repeating: 0, count: Int(silence.frameLength))
      let file = try AVAudioFile(
        forWriting: url, settings: format.settings, commonFormat: .pcmFormatInt16, interleaved: true
      )
      try file.write(from: silence)
      file.close()

      let probe = PhoneReadingProbe()
      let units = try [
        #"{"title":"渡口"}"#, #"{"title":"北岸","startMs":"4000"}"#,
        #"{"title":"归途","startMs":"8000"}"#,
      ].map { try LocalMediaDirectory.Unit(jsonUTF8Bytes: Data($0.utf8)) }
      let start = LocalMediaPosition(index: 1, positionMs: 5500)
      let context = LocalMediaContext(
        item: try Clip(
          jsonUTF8Bytes: Data(#"{"id":"disc","title":"静音样片","measuredSeconds":12}"#.utf8)),
        units: units, total: units.count, start: start, audioURL: url,
        page: { _ in throw URLError(.unsupportedURL) },
        chapter: { _ in throw URLError(.unsupportedURL) },
        report: { probe.reports.append($0) }, autoPlay: false, previousFile: nil, nextFile: nil)
      try await mount(LocalMusicPlayer(context: context), probe: probe, name: "music", music: true)
      let saved = try #require(probe.reports.first)
      #expect(saved.index == 1)
      #expect(abs(saved.positionMs - 5500) <= 10)
    }
  }
#endif
