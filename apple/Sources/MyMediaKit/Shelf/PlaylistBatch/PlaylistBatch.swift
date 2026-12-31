import MyMediaUI
import SwiftUI

/// A complete episode index in playback order, with one playable version per episode.
struct PlaylistBatch {
  let rows: [Clip]
  let current: String

  @MainActor init(source: Clip, episodes: [Clip]) {
    var seen = Set<String>()
    let candidates = episodes.filter {
      $0.playable && $0.isEpisode(of: source) && seen.insert($0.id).inserted
    }
    // The originally opened file may have disappeared since the detail page loaded.
    let preferred = candidates.first { $0.id == source.id } ?? Clip()
    let ids = DownloadSelection.versions(candidates, preferred: preferred)
    rows = candidates.filter { ids.contains($0.id) }
    current = source.id
  }

  private init(rows: [Clip], current: String) {
    self.rows = rows
    self.current = current
  }

  func season(_ season: String) -> Self {
    Self(rows: rows.filter { $0.season == season }, current: current)
  }

  func items(_ selected: Set<String>?) -> [String] {
    rows.compactMap { row in
      selected?.contains(row.id) == false ? nil : row.id
    }
  }

  var unfinished: Set<String> {
    Set(rows.lazy.filter { !$0.progress.watched }.map(\.id))
  }

  var remaining: Set<String>? {
    guard let index = rows.firstIndex(where: { $0.id == current }) else { return nil }
    return Set(rows[index...].map(\.id))
  }

  @MainActor var options: [MediaOption<String>] {
    rows.map { row in
      let season = EpisodeSection(id: row.season, items: []).title
      let label = row.season.isEmpty ? row.episodeCaption : season + " · " + row.episodeCaption
      return MediaOption(row.id, label + " · " + ClipProgress(item: row).label)
    }
  }
}

struct PlaylistBatchPicker: View {
  let batch: PlaylistBatch
  @Binding var selected: Set<String>?

  var body: some View {
    let count = batch.rows.count
    let choices = Binding(
      get: { selected ?? Set(batch.rows.map(\.id)) },
      set: { selected = $0 })
    VStack(alignment: .leading, spacing: 10) {
      HStack {
        Text("已选 \(selected?.count ?? count) / \(count) 集")
          .font(.headline).monospacedDigit()
        Spacer(minLength: 8)
        Menu("快速选择", systemImage: "checklist") {
          Button("全选") { selected = nil }
          Button("只选未看完") { selected = batch.unfinished }
          if let remaining = batch.remaining {
            Button("从本集起") { selected = remaining }
          }
          Button("清空选择") { selected = [] }
        }.fixedSize()
      }
      MediaMultiChoice("分集", selection: choices, options: batch.options)
        .labelsHidden()
      if selected?.isEmpty == true {
        Text("请选择要加入的分集。").font(.callout).foregroundStyle(.secondary)
      }
    }
  }
}
