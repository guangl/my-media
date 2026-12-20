import AVFoundation
import Foundation
import Testing

@testable import MyMediaKit

@Test func subtitleQueueChecksStatusAndRevision() throws {
  var clip = Clip()
  let client = PlaybackClient(address: "http://localhost:8787")
  #expect(throws: URLError.self) { try client.captionRequest(clip, submit: false) }
  clip.id = UUID().uuidString.lowercased()
  clip.libraryID = UUID().uuidString.lowercased()
  clip.revision = "7"
  let get = try client.captionRequest(clip, submit: false)
  #expect(get.url?.path == "/manage/subtitles/" + clip.libraryID)
  #expect(get.url?.query == "item=" + clip.id)
  #expect(get.httpBody == nil)
  for status in ["track", "hard", ""] {
    clip.chineseSubtitles = status
    #expect(throws: URLError.self) { try client.captionRequest(clip, submit: true) }
  }
  for status in ["unknown", "missing"] {
    clip.chineseSubtitles = status
    let post = try client.captionRequest(clip, submit: true)
    let body = try #require(post.httpBody)
    let object = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(post.httpMethod == "POST")
    #expect(object["review"] as? Bool == (status == "unknown"))
    #expect(object["items"] as? [[String: String]] == [["id": clip.id, "revision": "7"]])
  }
  let state = try JSONDecoder().decode(
    CaptionJobStatus.self,
    from: Data(
      """
      {"jobs":[{"id":"a","status":"queued","stale":false},{"id":"b","status":"running","stale":true}],
       "mirror":true,"inbox":false,"translation":true,"whisper":true}
      """.utf8))
  #expect(state.available == "在线搜索、翻译、语音转写")
  #expect(state.jobs.map(\.message) == ["已排队", "文件已替换，请重新核实"])
}

#if os(macOS)
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_FAILED_TRANSLATION"] != nil))
  @MainActor func playOriginalCaptionsAfterTranslationFailure() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PLAYBACK_URL"]))
    let id = try #require(env["MYMEDIA_FAILED_TRANSLATION"])
    let info = try await client.start(id, engine: "apple")
    try #require(info.sidecars == ["Failure.en.srt"])
    let original = try await info.loadSidecar(0, client: client)
    let player = AVPlayer(url: try client.mediaURL(info))
    player.isMuted = true
    await player.seek(to: CMTime(seconds: 1, preferredTimescale: 600))
    player.play()
    var frames = 0
    for _ in 0..<250 {
      if player.currentItem?.status == .readyToPlay { frames += 1 }
      let time = player.currentTime().seconds
      if frames >= 2, time >= 1.1 {
        #expect(original.text(at: time) == "fail")
        break
      }
      try await Task.sleep(for: .milliseconds(10))
    }
    #expect(frames >= 2 && player.currentTime().seconds >= 1.1)
    await client.close(info.session)
  }
#endif
