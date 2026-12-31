import Foundation
import MyMediaUI
import SwiftUI

struct FavoriteFilter {
  enum Scope { case all, works, people }
  enum Order: String, CaseIterable {
    case newest = "最近收藏"
    case oldest = "最早收藏"
    case name = "按名称"
  }

  var search = ""
  var scope = Scope.all
  var order = Order.newest

  var filtering: Bool { scope != .all || !search.isEmpty }

  mutating func showAll() {
    search = ""
    scope = .all
  }

  func results(in favorites: [Favorite], cards: [String: Clip]) -> [Favorite] {
    let term = search.trimmingCharacters(in: .whitespacesAndNewlines)
    let matches = favorites.filter { favorite in
      switch favorite.kind {
      case "work":
        guard scope != .people else { return false }
        if term.isEmpty || favorite.name.localizedStandardContains(term) { return true }
        guard let card = cards[favorite.itemID] else { return false }
        return card.title.localizedStandardContains(term)
          || card.series.localizedStandardContains(term)
      case "person":
        return scope != .works && (term.isEmpty || favorite.name.localizedStandardContains(term))
      default: return false
      }
    }

    // The server lists newest first. Pending local additions use the same order.
    switch order {
    case .newest: return matches
    case .oldest: return matches.reversed()
    case .name:
      return matches.map { favorite in
        let title = favorite.kind == "work" ? cards[favorite.itemID]?.workLabel ?? "" : ""
        return (favorite, title.isEmpty ? favorite.name : title)
      }.sorted { $0.1.localizedStandardCompare($1.1) == .orderedAscending }.map(\.0)
    }
  }
}

struct FavoriteControls: View {
  @Binding var filter: FavoriteFilter
  let mixed: Bool

  var body: some View {
    if mixed || filter.scope != .all {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 16) {
          scopes.fixedSize()
          Spacer(minLength: 0)
          searchAndOrder.frame(minWidth: 320, maxWidth: 420)
        }
        VStack(alignment: .leading, spacing: 12) {
          searchAndOrder
          scopes
        }
      }
    } else {
      searchAndOrder.frame(maxWidth: 420)
    }
  }

  private var scopes: some View {
    MediaFilterChips(
      "收藏类型", selection: $filter.scope,
      options: [MediaOption(.all, "全部"), MediaOption(.works, "影视作品"), MediaOption(.people, "演职员")])
  }

  private var searchAndOrder: some View {
    HStack(spacing: 12) {
      MediaSearchField("搜索收藏", text: $filter.search)
      Menu {
        Picker("收藏排序", selection: $filter.order) {
          ForEach(FavoriteFilter.Order.allCases, id: \.self) { order in
            Text(order.rawValue).tag(order)
          }
        }
      } label: {
        Label(filter.order.rawValue, systemImage: "arrow.up.arrow.down")
          #if os(iOS)
            .labelStyle(.iconOnly).frame(minWidth: 44, minHeight: 44)
          #endif
      }.fixedSize().accessibilityLabel("收藏排序").accessibilityValue(filter.order.rawValue)
    }
  }
}
