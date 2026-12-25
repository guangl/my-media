import MyMediaAPI

public struct ScanTask: Identifiable, Sendable, Equatable {
  public let id: String
  public let library: String
  public let status: String
  public let reason: String
  public let files: UInt32
  public let completedRoots: UInt32
  public let totalRoots: UInt32
  public let speed: Double
  public let etaSeconds: UInt32
  init(_ row: Mymedia_V1_Task) {
    id = row.id
    library = row.library
    status = row.status
    reason = row.reason
    files = row.files
    completedRoots = row.completedRoots
    totalRoots = row.totalRoots
    speed = row.speed
    etaSeconds = row.etaSeconds
  }
}
