import Foundation
import Testing

@testable import MyMediaKit

@Test func episodePlaybackRequiresACompletedVerifiedTransfer() throws {
  let bytes = Data(
    """
    {"detail":{"key":"a","episodes":[{"number":7,"tag":"t","status":"已交付","reason":"核验中"}],"specials":[]},
     "jobs":{"t":{"key":"a","n":7,"state":"完成","playableId":"clip",
        "readiness":{"stage":"subtitles","ready":false,"reason":"等待字幕"}}}}
    """.utf8)
  let value = try JSONDecoder().decode(SubscriptionProgress.self, from: bytes)
  let row = try #require(value.detail?.episodes.first)
  #expect(value.display(row).label == "待字幕")
  #expect(value.display(row).item == "clip")
  #expect(value.display(.init(number: 8, status: "已交付", reason: "", tag: "t")).item == nil)
  #expect(value.display(.init(number: 7, status: "校验中", reason: "", tag: nil)).item == nil)
}
