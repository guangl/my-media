import SwiftUI
import Testing

@testable import MyMediaUI

@MainActor
struct MediaNoticeTests {
  @Test func kindsRemainDistinctWithoutColor() {
    let kinds = MediaNoticeKind.allCases
    #expect(Set(kinds.map(\.symbol)).count == kinds.count)
    #expect(kinds.map(\.rawValue) == ["提示", "成功", "警告", "错误"])
  }

  @Test(arguments: [ColorScheme.light, .dark])
  func customTintKeepsWarningAndErrorRecognizable(_ scheme: ColorScheme) {
    let visible: [Double] = scheme == .dark ? [0.4, 0.9, 0.6] : [0.1, 0.3, 0.2]
    let faint: [Double] = scheme == .dark ? [0, 0, 0] : [1, 1, 1]
    for kind in [MediaNoticeKind.info, .success] {
      #expect(kind.color(visible, scheme: scheme) == MediaPalette.fill(visible, scheme: scheme))
      #expect(kind.color(faint, scheme: scheme) == MediaPalette.tint(scheme))
    }
    for kind in [MediaNoticeKind.warning, .error] {
      #expect(kind.color(visible, scheme: scheme) == kind.color(nil, scheme: scheme))
    }
  }

  @Test(arguments: [ColorScheme.light, .dark])
  func narrowRetryMovesBelowTheFullMessage(_ scheme: ColorScheme) throws {
    let message = "请检查服务地址、网络和数据库连接。"
    let notice = MediaNotice(message, .error) {
      MediaRetry("重新连接") {}
    }.environment(\.colorScheme, scheme)
    let wide = try #require(ImageRenderer(content: notice.frame(width: 540)).cgImage)
    let narrow = try #require(ImageRenderer(content: notice.frame(width: 190)).cgImage)
    let large = try #require(
      ImageRenderer(content: notice.frame(width: 190).dynamicTypeSize(.accessibility3)).cgImage)
    let messageOnly = try #require(
      ImageRenderer(content: MediaNotice(message, .error).frame(width: 190)).cgImage)

    #expect(narrow.width == 190 && large.width == 190)
    #expect(narrow.height > wide.height)
    #expect(narrow.height >= messageOnly.height + Int(MediaMetrics.inlineHeight))
    #expect(large.height >= narrow.height)
  }
}
