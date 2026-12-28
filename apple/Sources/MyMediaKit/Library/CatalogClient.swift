import Foundation
import MyMediaAPI

typealias Clip = Mymedia_V1_CatalogItem

struct CatalogClient: Sendable {
  typealias Request = Mymedia_V1_CatalogRequest
  typealias Page = Mymedia_V1_CatalogResponse
  private let read: @Sendable (Request) async throws -> Page

  init(_ address: String, timeout: TimeInterval = 5) {
    read = { try await SystemRPC(address).catalog(request: $0, timeout: timeout) }
  }

  init(read: @escaping @Sendable (Request) async throws -> Page) {
    self.read = read
  }

  func fetch(_ request: Request) async throws -> Page {
    try Task.checkCancellation()
    let page = try await read(request)
    try Task.checkCancellation()
    return page
  }

  func clips(_ ids: [String]) async throws -> [Clip] {
    var result: [Clip] = []
    let limit = 50
    for offset in stride(from: 0, to: ids.count, by: limit) {
      var request = Request()
      request.includeProgress = true
      request.skipStats = true
      request.itemIds = Array(ids[offset..<min(ids.count, offset + limit)])
      result += try await fetch(request).items
    }
    return result
  }
}

extension PlaybackClient {
  func clips(_ ids: [String]) async throws -> [Clip] {
    try await CatalogClient(address).clips(ids)
  }
}
