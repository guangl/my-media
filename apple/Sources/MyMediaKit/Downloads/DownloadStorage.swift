import MyMediaUI
import SwiftData
import SwiftUI

extension DownloadStore {
  func allCopies(_ server: String) throws -> [OfflineCopy] {
    try context.fetch(
      FetchDescriptor<OfflineCopy>(
        predicate: #Predicate { $0.server == server },
        sortBy: [
          SortDescriptor(\.priority, order: .reverse), SortDescriptor(\.title),
          SortDescriptor(\.item),
        ]))
  }

  func removable(_ row: OfflineCopy) -> Bool {
    row.watched && row.ready && !row.queued && !running(row) && playing[row.key] == nil
  }

  static func upcoming(after current: Clip, rows: [Clip], count: Int) -> [Clip] {
    guard let number = Int(current.episode), number >= 0, number < Int.max - 5,
      !current.series.isEmpty, count > 0
    else { return [] }
    var result = [Clip]()
    for next in (number + 1)...(number + min(count, 5)) {
      let choices = rows.filter {
        $0.playable && $0.libraryID == current.libraryID && $0.series == current.series
          && $0.workKey == current.workKey && $0.season == current.season && Int($0.episode) == next
      }
      guard let row = choices.first else { break }
      if !choices.contains(where: { $0.progress.watched }) { result.append(row) }
    }
    return result
  }

  func scheduleNext(_ clip: Clip, server: String) {
    let count = UserDefaults.standard.integer(forKey: "smartDownloadCount")
    guard count > 0, !clip.series.isEmpty, !clip.episode.isEmpty else { return }
    Task {
      let rows: [Clip]
      do {
        rows = try await EpisodeWindow.fetch(
          PlaybackClient(address: server), library: clip.libraryID, clip: clip, anchor: clip.id
        ).items
      } catch {
        rows = (try? await LibraryMirror.shared?.episodes(server, relativeTo: clip)) ?? []
      }
      guard UserDefaults.standard.integer(forKey: "smartDownloadCount") == count,
        let existing = try? allCopies(server)
      else { return }
      let pending = Self.missing(after: clip, rows: rows, count: count, existing: existing)
      if !pending.isEmpty { enqueue(pending, server: server) }
    }
  }
  static func missing(after clip: Clip, rows: [Clip], count: Int, existing: [OfflineCopy]) -> [Clip]
  {
    Self.upcoming(after: clip, rows: rows, count: count).filter { next in
      !existing.contains { copy in
        guard let item = copy.clip else { return false }
        return item.libraryID == next.libraryID && item.workKey == next.workKey
          && item.series == next.series && item.season == next.season
          && item.episode == next.episode
      }
    }
  }
}

struct DownloadStorage: View {
  let store: DownloadStore
  let server: String
  @Environment(\.dismiss) private var dismiss
  @State private var selected: Set<UUID> = []
  @State private var copies = [OfflineCopy]()
  @State private var issue = ""

  private func bytes(_ value: Int64) -> String {
    ByteCountFormatter.string(fromByteCount: value, countStyle: .file)
  }

  var body: some View {
    NavigationStack {
      List {
        Section("视频文件") {
          LabeledContent("本机占用", value: bytes(copies.reduce(0) { $0 + $1.received }))
          if let free = store.available { LabeledContent("剩余空间", value: bytes(free)) }
          Button("清理全部已看副本", role: .destructive) { prepare(copies) }.buttonStyle(
            MediaButtonStyle(.inline)
          )
          .disabled(!copies.contains { store.removable($0) })
          if !issue.isEmpty { Text(issue).foregroundStyle(.secondary) }
        }
        let groups = Dictionary(grouping: copies) { row in
          guard let clip = row.clip else { return [row.item] }
          return [clip.libraryID, clip.workKey, clip.series.isEmpty ? clip.title : clip.series]
        }
        ForEach(groups.keys.sorted { $0.lexicographicallyPrecedes($1) }, id: \.self) { key in
          let rows = groups[key] ?? []
          Section(key.last ?? "") {
            LabeledContent("\(rows.count) 个文件", value: bytes(rows.reduce(0) { $0 + $1.received }))
            Button("清理该作品已看副本", role: .destructive) { prepare(rows) }.buttonStyle(
              MediaButtonStyle(.inline)
            )
            .disabled(!rows.contains { store.removable($0) })
          }
        }
      }
      .navigationTitle("存储管理")
      .toolbar { Button("完成") { dismiss() } }
      .task(id: store.revision) {
        do { copies = try store.allCopies(server) } catch { issue = "无法读取本机下载" }
      }
      .alert(
        "移除 \(selected.count) 个已看副本？",
        isPresented: Binding(
          get: { !selected.isEmpty }, set: { if !$0 { selected = [] } }), presenting: selected
      ) { keys in
        Button("移除", role: .destructive) {
          issue = ""
          for row in copies where keys.contains(row.key) && store.removable(row) {
            do { try store.remove(row) } catch { issue = "部分副本未能移除" }
          }
        }
        Button("取消", role: .cancel) {}
      } message: { _ in
        Text("只移除本机视频及附属文件，保留 NAS 原文件和观看记录。")
      }
    }
  }

  private func prepare(_ rows: [OfflineCopy]) {
    selected = Set(rows.filter { store.removable($0) }.map(\.key))
  }
}
