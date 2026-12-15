import Foundation

actor NetworkSample {
  static let shared = NetworkSample()
  private struct Measurement {
    let address: String
    let time: ContinuousClock.Instant
    let limit: Int
  }
  private var last: Measurement?

  // Reserve 25% for bitrate spikes and other LAN traffic.
  static func budget(seconds: Double) -> Int? {
    guard seconds.isFinite, seconds > 0 else { return nil }
    return Int(max(1, min(1000, Double(1 << 20) * 8 * 0.75 / seconds / 1e6)))
  }

  func limit(_ address: String) async -> Int? {
    guard let base = URL(string: address), ["http", "https"].contains(base.scheme),
      base.host != nil
    else { return nil }
    if let last, last.address == address, last.time.duration(to: .now) < .seconds(60) {
      return last.limit
    }
    let endpoint = base.appending(path: "api/network-sample")
    let request = URLRequest(
      url: endpoint, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 1)
    let start = ContinuousClock.now
    guard let (data, response) = try? await URLSession.shared.data(for: request),
      !Task.isCancelled, response.url == endpoint,
      (response as? HTTPURLResponse)?.statusCode == 200,
      data.count == 1 << 20,
      let limit = Self.budget(seconds: start.duration(to: .now) / .seconds(1))
    else { return nil }
    last = Measurement(address: address, time: .now, limit: limit)
    return limit
  }
}
