import Foundation
import SwiftData

@main
struct LibraryPaging {
  @MainActor static func main() throws {
    let url = URL(filePath: CommandLine.arguments[1])
    let config = ModelConfiguration(url: url, cloudKitDatabase: .none)
    let store = try ModelContainer(for: LibraryCard.self, configurations: config)
    func key(_ index: Int) -> String { String(format: "%08d", index) }
    if CommandLine.arguments[2] == "seed" {
      for start in stride(from: 1, through: 100_000, by: 500) {
        try autoreleasepool {
          let context = ModelContext(store)
          context.autosaveEnabled = false
          for index in start..<(start + 500) {
            context.insert(LibraryCard(id: key(index), title: "影片 \(index)"))
          }
          try context.save()
        }
      }
      return
    }
    for offset in [0, 90_000] {
      for size in [10, 50, 100] {
        let context = ModelContext(store)
        let cursor = offset == 0 ? "" : key(offset)
        let start = ContinuousClock.now
        let rows = try LibraryCard.page(context, after: cursor, limit: size)
        precondition(rows.map(\.title) == (1...size).map { "影片 \(offset + $0)" })
        print("offset=\(offset) size=\(size) elapsed=\(start.duration(to: .now))")
      }
    }
  }
}
