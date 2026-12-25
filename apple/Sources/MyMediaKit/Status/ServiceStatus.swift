import MyMediaAPI

public struct ServiceStatus: Sendable {
  public let version: String
  public let database: String
  public let initialized: Bool

  init(_ response: Mymedia_V1_GetStatusResponse) {
    version = response.version
    database = response.database
    initialized = response.initialized
  }
}
