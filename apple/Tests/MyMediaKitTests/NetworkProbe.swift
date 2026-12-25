import Foundation
@testable import MyMediaKit

extension PlaybackClient {
  func probe(_ info: SessionInfo, head: Bool) async throws -> (seconds: Double, bytes: Int) {
    let url = try mediaURL(info).deletingLastPathComponent().appending(path: "speed-test")
    var request = URLRequest(
      url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: head ? 3 : 8)
    request.httpMethod = head ? "HEAD" : "GET"
    let start = ContinuousClock.now
    let (bytes, response) = try await URLSession.shared.data(for: request)
    let seconds = start.duration(to: .now) / .seconds(1)
    guard (response as? HTTPURLResponse)?.statusCode == 200,
      bytes.count == (head ? 0 : 4 << 20)
    else { throw URLError(.badServerResponse) }
    return (seconds, bytes.count)
  }

  func measureNetwork(_ info: SessionInfo) async -> String {
    do {
      let sample = try await probe(info, head: false)
      return String(
        format: "局域网实测 %.1f Mbps", Double(sample.bytes) * 8 / 1e6 / max(0.001, sample.seconds))
    } catch { return "无法完成测速" }
  }

  func measure(_ info: SessionInfo) async -> String {
    do {
      var request = URLRequest(
        url: try mediaURL(info), cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 8)
      request.setValue("bytes=0-4194303", forHTTPHeaderField: "Range")
      let start = Date()
      let (data, response) = try await URLSession.shared.data(for: request)
      guard (response as? HTTPURLResponse)?.statusCode == 206 else { return "服务器未返回分段数据" }
      return String(
        format: "直放实测 %.1f Mbps",
        Double(data.count) * 8 / 1e6 / max(0.001, Date().timeIntervalSince(start)))
    } catch { return "无法完成测速" }
  }
}
