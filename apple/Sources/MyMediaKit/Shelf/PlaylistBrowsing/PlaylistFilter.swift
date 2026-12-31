import Foundation
import MyMediaUI
import SwiftUI

struct PlaylistFilter {
  var query = ""
  var status: LibraryViewingStatus?

  struct Results {
    let rows: [Clip]
    let queue: [Clip]
    let start: Clip?
    let playTitle: String
  }

  func results(_ clips: [Clip], list: Playlist) -> Results {
    let search = ShelfSearch(query)
    let filtered = status != nil || !search.isEmpty
    let rows =
      filtered
      ? clips.filter { clip in
        (status == nil || status == clip.itemViewingStatus) && search.matches(clip)
      } : clips
    let queue = rows.filter(\.playable)
    // Filtering makes a temporary queue. Only the whole playlist follows the saved cursor.
    let current = filtered ? nil : queue.first { $0.id == list.currentID }
    let start = current ?? queue.first
    let action = status == .unwatched ? "只播未看" : "播放筛选结果"
    let title = filtered ? "\(action) · \(queue.count) 项" : start.map(list.playTitle) ?? ""
    return Results(rows: rows, queue: queue, start: start, playTitle: title)
  }

}

struct PlaylistFilters: View {
  @Binding var filter: PlaylistFilter

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 16) {
        search.frame(minWidth: 240, maxWidth: 420)
        Spacer(minLength: 0)
        choices.fixedSize()
      }
      VStack(alignment: .leading, spacing: 10) {
        search
        choices
      }
    }
  }

  private var search: some View {
    MediaSearchField("搜索片名、分集标题或集号", text: $filter.query)
  }

  private var choices: some View {
    MediaFilterChips(
      "观看状态", selection: $filter.status,
      options: [
        .init(nil, "全部"), .init(.unwatched, "未看"), .init(.watching, "观看中"),
        .init(.finished, "已看"),
      ])
  }
}
