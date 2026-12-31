import Foundation
import MyMediaUI
import SwiftUI

struct FavoriteFilter: Equatable {
  enum Scope { case all, works, people }
  enum Order: String, CaseIterable {
    case recent = "最近收藏"
    case oldest = "最早收藏"
    case name = "按名称"
  }

  var query = ""
  var scope = Scope.all
  var order = Order.recent

  func results(in favorites: [Favorite], cards: [String: Clip]) -> (
    works: [Favorite], people: [Favorite]
  ) {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    var works: [Favorite] = []
    var people: [Favorite] = []
    for favorite in favorites {
      switch favorite.kind {
      case "work" where scope != .people:
        if term.isEmpty || favorite.name.localizedStandardContains(term) {
          works.append(favorite)
        } else if let card = cards[favorite.itemID],
          card.title.localizedStandardContains(term) || card.series.localizedStandardContains(term)
        {
          works.append(favorite)
        }
      case "person" where scope != .works:
        if term.isEmpty || favorite.name.localizedStandardContains(term) { people.append(favorite) }
      default: break
      }
    }

    // Both the shelf and pending local additions are already newest first.
    switch order {
    case .recent: break
    case .oldest:
      works.reverse()
      people.reverse()
    case .name:
      works = works.map { favorite in
        let label = cards[favorite.itemID]?.workLabel ?? ""
        return (favorite, label.isEmpty ? favorite.name : label)
      }.sorted { $0.1.localizedStandardCompare($1.1) == .orderedAscending }.map(\.0)
      people.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }
    return (works, people)
  }
}

struct FavoriteControls: View {
  @Binding var filter: FavoriteFilter

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 16) {
        scope.frame(minWidth: 230, maxWidth: 300)
        Spacer(minLength: 0)
        search.frame(minWidth: 220, maxWidth: 340)
        order
      }
      VStack(spacing: 12) {
        HStack(spacing: 10) {
          search
          order
        }
        scope
      }
    }
  }

  private var search: some View {
    MediaSearchField("搜索片名或演职员", text: $filter.query)
  }

  private var scope: some View {
    MediaChoiceGroup(
      "收藏类别", selection: $filter.scope,
      options: [(.all, "全部"), (.works, "作品"), (.people, "演职员")])
  }

  private var order: some View {
    Picker("收藏排序", selection: $filter.order) {
      ForEach(FavoriteFilter.Order.allCases, id: \.self) { order in
        Text(order.rawValue).tag(order)
      }
    }.labelsHidden().pickerStyle(.menu).fixedSize()
  }
}
