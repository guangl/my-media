import Foundation
import MyMediaAPI
import SwiftUI

/// An AV identity is scoped to the library that issued it. Display names can change.
struct ActressCredit: Identifiable, Hashable {
  let libraryID: String
  let id: UUID
  let name: String

  private struct Entry: Decodable {
    let id: String
    let name: String
  }

  static func read(_ clip: Clip) -> [Self] {
    guard clip.provider == "av", !clip.libraryID.isEmpty,
      let entries = try? JSONDecoder().decode(
        [Entry].self, from: Data(clip.detail("_actressCredits").utf8))
    else { return [] }
    var seen = Set<UUID>()
    return entries.compactMap { entry in
      let name = entry.name.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !name.isEmpty, let id = UUID(uuidString: entry.id), seen.insert(id).inserted
      else { return nil }
      return Self(libraryID: clip.libraryID, id: id, name: name)
    }
  }

  var person: Favorite {
    .with {
      $0.kind = "person"
      $0.name = name
    }
  }

  func request(_ filters: CatalogRules) -> CatalogClient.Request {
    var rules = filters
    rules["actressId"] = id.uuidString.lowercased()
    rules.order = "release_desc"
    var request = CatalogQuery(library: libraryID, search: "", filter: "", rules: rules)
      .request(after: "")
    // Keep all the credits for the next detail page, including co-stars.
    request.displayOnly = false
    return request
  }
}

extension Clip {
  var actressCredits: [ActressCredit] { ActressCredit.read(self) }
}

struct ActressLink<Label: View>: View {
  let store: ShelfStore
  let actress: ActressCredit
  @ViewBuilder let label: () -> Label

  var body: some View {
    NavigationLink {
      CreditProfile(store: store, person: actress.person, actress: actress)
    } label: {
      label()
    }
    .accessibilityLabel("查看\(actress.name)的片库作品")
    .accessibilityIdentifier("actress.\(actress.id.uuidString.lowercased())")
  }
}

enum ActressPortrait: Hashable {
  case identity(UUID)
  case favoriteName(String)

  func url(for client: PlaybackClient) throws -> URL {
    guard let base = URL(string: client.address), ["http", "https"].contains(base.scheme),
      base.host != nil
    else { throw URLError(.badURL) }
    let query: URLQueryItem
    switch self {
    case .identity(let id):
      query = URLQueryItem(name: "id", value: id.uuidString.lowercased())
    case .favoriteName(let name):
      query = URLQueryItem(name: "name", value: name)
    }
    return base.appending(path: "api/actresses/portrait").appending(queryItems: [query])
  }
}
