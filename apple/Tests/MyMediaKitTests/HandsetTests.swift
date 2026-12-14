#if os(macOS)
  import Foundation
  import Testing

  @testable import MyMediaKit

  // Opt in only with a disposable fixture shared with the iPhone debug player.
  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_HANDSET_TEST"] == "1"))
  @MainActor func resumeFromPhoneAndPauseOnMac() async throws {
    let env = ProcessInfo.processInfo.environment
    let client = PlaybackClient(address: try #require(env["MYMEDIA_PROBE_URL"]))
    var clip = Clip()
    clip.id = try #require(env["MYMEDIA_PROBE_ITEM"])
    let previous = try await client.records("history", item: clip.id)
    let phone = try #require(previous.records.first)
    #expect(phone.device == "iPhone")
    try #require(!phone.watched && phone.position > 0)
    let model = PlayerModel(client: client)
    defer { model.close() }
    await model.open(clip, preload: true)
    let info = try #require(model.info)
    #expect(abs(info.position - phone.position) < 0.01)
    model.native.isMuted = true
    model.setVolume(0)
    model.pause(false)
    for _ in 0..<160 where model.current < phone.position + 1 {
      model.draw()
      model.tick()
      try await Task.sleep(for: .milliseconds(25))
    }
    model.pause(true)
    try #require(model.current > phone.position + 0.8)
    for _ in 0..<50 {
      let reply = try await client.records("resume", item: clip.id)
      if let resume = reply.records.first, resume.session == info.session {
        #expect(abs(resume.position - model.current) < 0.1)
        print(
          "Phone pause", phone.position, "Mac resume", info.position, "Mac pause", resume.position)
        return
      }
      try await Task.sleep(for: .milliseconds(100))
    }
    Issue.record("Mac pause did not reach the server")
  }
#endif
