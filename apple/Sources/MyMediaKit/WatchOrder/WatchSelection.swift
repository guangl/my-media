import Foundation
import SwiftUI

struct WatchCandidate: Decodable, Identifiable, Equatable {
  let id: String
  let season: String
  let episode: String
  let title: String
  let air: String?
  let label: String
  let primaryWork: Bool
  let filename: String
  struct Plan: Decodable, Equatable {
    let relation: String
    let special: Bool
    let airRank: Int
    let storyRank: Int
  }
  let plan: Plan?

  var special: Bool { plan?.special == true }
  var recap: Bool { plan?.relation == "recap" }
  var relation: String {
    switch plan?.relation {
    case "main": "正篇"
    case "prequel": "前传"
    case "sequel": "续作"
    case "movie": "剧场版"
    case "side_story": "外传"
    case "special": "特别篇"
    case "ova": "OVA"
    case "oad": "OAD"
    case "recap": "总集篇"
    case "related": "关联作品"
    default: ""
    }
  }
  var display: String {
    [title, episode.isEmpty ? "" : "S" + season + " E" + episode, label]
      .filter { !$0.isEmpty }.joined(separator: " · ")
  }
  var rowTitle: String {
    let number =
      episode.isEmpty
      ? "" : (season.isEmpty ? "第 " + episode + " 集" : "S" + season + " E" + episode)
    let name = primaryWork && !number.isEmpty ? "" : title
    return [name, number, label == name ? "" : label].filter { !$0.isEmpty }.joined(
      separator: " · ")
  }

  static func precedes(_ lhs: Self, _ rhs: Self, byAir: Bool) -> Bool {
    guard let left = lhs.plan, let right = rhs.plan else { return lhs.id < rhs.id }
    return byAir ? left.airRank < right.airRank : left.storyRank < right.storyRank
  }

}

struct WatchSelection: Equatable {
  var rows: [WatchCandidate] = []
  var omitted = Set<String>()
  var skipSpecials = false
  var skipRecaps = false
  enum Ordering { case air, story }
  var ordering: Ordering? = .air
  var title = ""
  func skipped(_ row: WatchCandidate) -> Bool {
    (skipSpecials && row.special) || (skipRecaps && row.recap)
  }

  func includes(_ row: WatchCandidate) -> Bool {
    !skipped(row) && !omitted.contains(row.id)
  }

  var allSelected: Bool { rows.allSatisfy { skipped($0) || includes($0) } }

  mutating func toggleAll() {
    let ids = rows.filter { !skipped($0) }.map(\.id)
    if allSelected { omitted.formUnion(ids) } else { omitted.subtract(ids) }
  }

  mutating func shift(_ id: String, by step: Int) {
    guard let index = rows.firstIndex(where: { $0.id == id }), rows.indices.contains(index + step)
    else { return }
    rows.swapAt(index, index + step)
    ordering = nil
  }

  var playlist: Playlist {
    var list = Playlist.new(rows.filter(includes).map(\.id))
    list.title = title
    return list
  }

  var hasPlan: Bool { rows.allSatisfy { $0.plan != nil } }

  mutating func sortRows(by preset: Ordering) {
    guard hasPlan else {
      ordering = nil
      return
    }
    ordering = preset
    let byAir = preset == .air
    rows.sort { WatchCandidate.precedes($0, $1, byAir: byAir) }
  }

  mutating func move(_ source: IndexSet, to destination: Int) {
    rows.move(fromOffsets: source, toOffset: destination)
    ordering = nil
  }

  mutating func toggle(_ id: String) {
    if !omitted.insert(id).inserted { omitted.remove(id) }
  }
}
