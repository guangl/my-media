import Foundation
import SwiftData

@Model public final class LibraryCard {
  #Index<LibraryCard>([\.stableID])
  @Attribute(.unique) public var stableID: String
  public var title: String
  public init(id: String, title: String) {
    self.stableID = id
    self.title = title
  }
  @MainActor public static func page(
    _ context: ModelContext, after cursor: String = "", limit: Int = 50
  ) throws -> [LibraryCard] {
    var query = FetchDescriptor<LibraryCard>(
      predicate: #Predicate { $0.stableID > cursor }, sortBy: [SortDescriptor(\.stableID)])
    query.fetchLimit = min(100, max(1, limit))
    return try context.fetch(query)
  }
}
