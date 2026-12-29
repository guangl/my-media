import SwiftUI

enum MediaRoute: Hashable {
  case home, subscriptions, library, personal, favorites, downloads, search, settings
  case collection(String)
  case playlist(String)
  case smart(library: String, name: String)

  var searchLibrary: String? {
    switch self {
    case .collection(let id), .smart(let id, _): id
    default: nil
    }
  }

  var hasSearchField: Bool {
    switch self {
    case .library, .collection, .search: true
    default: false
    }
  }
}

@MainActor final class CatalogLocations {
  struct Location {
    let offset: CGFloat
    let batches: Int
    let byTitle: Bool
  }
  private var storage: [CatalogQuery: Location] = [:]
  func save(_ query: CatalogQuery, y offset: CGFloat, batches: Int, byTitle: Bool = false) {
    guard query.search.isEmpty, query.rules.order != "random", offset.isFinite else { return }
    if offset <= 0 && !byTitle {
      storage.removeValue(forKey: query)
      return
    }
    if storage.count >= 32, storage[query] == nil, let key = storage.keys.first {
      storage.removeValue(forKey: key)
    }
    storage[query] = Location(offset: max(0, offset), batches: batches, byTitle: byTitle)
  }
  func read(_ query: CatalogQuery) -> Location? { storage[query] }
}
extension EnvironmentValues {
  @Entry var catalogLocations: CatalogLocations?
}

extension ScenePhase {
  var monitorsViewing: Bool {
    #if os(macOS)
      // A visible window can be inactive while the user controls another device.
      self != .background
    #else
      self == .active
    #endif
  }
}
