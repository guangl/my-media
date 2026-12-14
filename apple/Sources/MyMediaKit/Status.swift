import Foundation

public struct ServiceStatus: Decodable, Sendable {
  public let version: String
  public let database: String
  public let foregroundSlots: UInt32?
  public let backgroundSlots: UInt32?
}

public enum StatusClient {
  public static func fetch(_ address: String) async throws -> ServiceStatus {
    guard let base = URL(string: address),
      ["http", "https"].contains(base.scheme?.lowercased() ?? ""),
      let host = base.host, !host.isEmpty,
      base.user == nil, base.password == nil, base.query == nil, base.fragment == nil
    else { throw URLError(.badURL) }
    var request = URLRequest(
      url: base.appending(path: "mymedia.v1.SystemService/GetStatus"), timeoutInterval: 5)
    request.httpMethod = "POST"
    request.httpBody = Data("{}".utf8)
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.setValue("1", forHTTPHeaderField: "Connect-Protocol-Version")
    let (data, response) = try await URLSession.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode(ServiceStatus.self, from: data)
  }
}
