import Foundation
import MyMediaAPI
import MyMediaTransport
import MyMediaUI
import SwiftUI
import Testing

@testable import MyMediaKit

@Test @MainActor func firstLaunchKeepsLegacyServerNamesOutOfConnectionErrors() async {
  #expect(MediaIdentity.name == "片屿")
  let connection = WelcomeConnection()
  let address = "https://mymedia.example.com"
  for (database, expected) in [
    ("unconfigured", "服务器尚未完成初始化。"),
    ("unavailable", "数据库暂不可用，请检查服务端。"),
  ] {
    let result = await connection.check(address) { _ in
      ServiceStatus(
        .with {
          $0.serverName = "MyMedia"
          $0.database = database
        })
    }
    #expect(result == nil)
    #expect(connection.message == expected)
    #expect(
      connection.setup?.absoluteString == (database == "unconfigured" ? address + "/setup" : nil))
  }
  let rejected = await connection.check(address) { _ in
    throw ConnectError(code: .unavailable, message: "MyMedia unavailable")
  }
  #expect(rejected == nil && connection.message == "无法连接。请确认服务端已启动，再检查地址和端口。")
  for (code, expected) in [
    (URLError.Code.cannotConnectToHost, "无法连接服务器"),
    (.badURL, "请输入有效的域名"),
    (.secureConnectionFailed, "HTTPS 验证失败"),
    (.unknown, "片屿连接失败"),
  ] {
    let result = await connection.check(address) { _ in
      throw URLError(code, userInfo: [NSLocalizedDescriptionKey: "MyMedia连接失败"])
    }
    #expect(result == nil && connection.setup == nil && !connection.busy)
    #expect(connection.message.hasPrefix(expected))
    #expect(!connection.message.contains("MyMedia"))
  }
}

@Test func playbackErrorsPreserveTechnicalAddresses() {
  let details = "https://mymedia.example.com/MyMedia · mymedia://search · mymedia.v1.SystemService"
  let error = NSError(
    domain: "Playback", code: 1,
    userInfo: [NSLocalizedDescriptionKey: "MyMedia unavailable. 无法播放 MyMedia。\(details)"])
  #expect(MediaIdentity.errorMessage(error) == "片屿 unavailable. 无法播放 片屿。\(details)")
}

#if os(macOS)
  @Test @MainActor func tintedWidgetKeepsPlayTextDistinctFromCapsule() throws {
    for width in [132, 300] {
      let label = MediaPlayLabel("继续观看", outlined: true)
        .frame(width: CGFloat(width)).environment(\.colorScheme, .dark)
      let image = try #require(ImageRenderer(content: label).cgImage)
      // WidgetKit tinting uses opacity. Check for glyphs and clear space inside the border.
      let context = try #require(
        CGContext(
          data: nil, width: width, height: image.height, bitsPerComponent: 8,
          bytesPerRow: width * 4,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: image.height))
      let pixels = try #require(context.data).assumingMemoryBound(to: UInt8.self)
      var ink = 0
      for row in (image.height / 2 - 10)..<(image.height / 2 + 10) {
        for column in (width / 2 - 30)..<(width / 2 + 30)
        where pixels[(row * width + column) * 4 + 3] > 128 {
          ink += 1
        }
      }
      #expect(ink > 40 && ink < 1000)
    }
  }

  @Test func systemSurfacesUsePianyuEvenWhenDisplayNameFallsBack() throws {
    let phone = URL(filePath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent().deletingLastPathComponent().appending(path: "Phone")
    for (path, expected) in [
      ("Info.plist", "片屿"), ("Live/Info.plist", "片屿实时活动"),
    ] {
      let data = try Data(contentsOf: phone.appending(path: path))
      let info = try #require(
        PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any])
      #expect(info["CFBundleDisplayName"] as? String == expected)
      #expect(info["CFBundleName"] as? String == expected)
      if path == "Info.plist" {
        #expect(info["NSSupportsLiveActivities"] as? Bool == true)
        #expect(info["CFBundleURLTypes"] != nil)
      }
    }
  }
#endif

@Test func spotlightReindexesAfterRenameEvenWithUnchangedLibrary() {
  let address = "https://mymedia.example.com"
  let old = [address, "123"]
  let snapshot = LibraryMirror.spotlightSnapshot(address: address, cursor: "123")
  #expect(snapshot != old)
  #expect(snapshot == old + ["片屿"])
  #expect(snapshot != LibraryMirror.spotlightSnapshot(address: address, cursor: "124"))
}
