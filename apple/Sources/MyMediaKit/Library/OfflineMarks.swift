import Foundation
import MyMediaUI
import Observation
import SwiftUI

struct PendingMark: Codable, Equatable {
  let watched: Bool
  let timestamp: Double
}

@MainActor @Observable
final class OfflineMarks {
  static let shared = OfflineMarks()
  private let storage: UserDefaults
  private let key = "MyMedia.offlineMarks"
  private var pending: [String: [String: PendingMark]]
  private var sending = Set<String>()
  private(set) var warnings = [String: String]()
  private(set) var resolved = [String: Bool]()

  init(storage: UserDefaults = .standard) {
    self.storage = storage
    let bytes = storage.data(forKey: key) ?? Data()
    pending = (try? JSONDecoder().decode([String: [String: PendingMark]].self, from: bytes)) ?? [:]
  }

  func value(_ address: String, item: String) -> PendingMark? { pending[address]?[item] }

  func record(_ address: String, item: String, watched: Bool) {
    record(address, items: [item], watched: watched)
  }

  func record(_ address: String, items: Set<String>, watched: Bool) {
    let change = PendingMark(watched: watched, timestamp: ViewingClock.shared.now(address))
    for item in items {
      warnings[address + item] = nil
      resolved[address + item] = nil
      pending[address, default: [:]][item] = change
    }
    storage.set(try? JSONEncoder().encode(pending), forKey: key)
  }

  func flush(_ client: PlaybackClient) async {
    await flush(client.address, send: client.watch, fetch: client.clips)
  }

  func flush(
    _ address: String, send: @MainActor (WatchRequest) async throws -> WatchReply,
    fetch: @MainActor ([String]) async throws -> [Clip]
  ) async {
    await replay(address) { request in
      let result = try await send(request)
      guard self.value(address, item: request.itemID)?.timestamp == request.offlineStarted else {
        return
      }
      if result.affected == 0 {
        guard let item = try await fetch([request.itemID]).first else {
          self.warnings[address + request.itemID] = "原条目已移除，无法更新观看状态。"
          return
        }
        guard self.value(address, item: request.itemID)?.timestamp == request.offlineStarted else {
          return
        }
        self.resolved[address + request.itemID] = item.progress.watched
        self.apply(
          address, item: item.id, watched: item.progress.watched, position: item.progress.position)
        try await LibraryMirror.shared?.progress(
          address, item: item.id, watched: item.progress.watched,
          position: item.progress.position)
      } else {
        self.resolved[address + request.itemID] = request.watched
        try await LibraryMirror.shared?.progress(
          address, item: request.itemID, watched: request.watched, position: 0)
      }
    }
  }

  func replay(_ address: String, send: @MainActor (WatchRequest) async throws -> Void) async {
    guard pending[address]?.isEmpty == false, sending.insert(address).inserted else { return }
    defer { sending.remove(address) }
    while let (item, change) = pending[address]?.first {
      var request = WatchRequest()
      request.action = "mark"
      request.scope = "item"
      request.itemID = item
      request.watched = change.watched
      request.offlineStarted = change.timestamp
      do {
        try Task.checkCancellation()
        try await send(request)
      } catch { return }
      if pending[address]?[item] == change {
        pending[address]?[item] = nil
        storage.set(try? JSONEncoder().encode(pending), forKey: key)
      }
    }
  }

  func markCopies(_ rows: [Clip], address: String, watched: Bool, store: DownloadStore? = .shared) {
    record(address, items: Set(rows.map(\.id)), watched: watched)
    for row in rows { apply(address, item: row.id, watched: watched, position: 0, store: store) }
  }

  func apply(
    _ address: String, item: String, watched: Bool, position: Double,
    store: DownloadStore? = .shared
  ) {
    if let store, let copy = try? store.lookup(address, item: item) {
      copy.watched = watched
      copy.position = position
      store.persist()
    }
  }
}

struct OfflineMarkButton: View {
  let client: PlaybackClient
  let clip: Clip
  var copy: OfflineCopy?
  var batchAction: (() -> Void)?
  @State private var latest: Bool?
  @State private var batch = false
  private let marks = OfflineMarks.shared

  var body: some View {
    let pending = marks.value(client.address, item: clip.id)
    let watched =
      pending?.watched ?? copy?.watched ?? marks.resolved[client.address + clip.id] ?? latest
      ?? clip.progress.watched
    Button(watched ? "标为未看" : "标为已看", systemImage: watched ? "eye.slash" : "eye") {
      latest = !watched
      marks.markCopies([clip], address: client.address, watched: !watched)
      Task { await marks.flush(client) }
    }.buttonStyle(MediaButtonStyle(.inline))
    if !clip.workKey.isEmpty && !clip.episode.isEmpty {
      Button("批量标记", systemImage: "checklist") {
        if let batchAction { batchAction() } else { batch = true }
      }
      .buttonStyle(MediaButtonStyle(.inline))
      .mediaSheet(isPresented: $batch) {
        BatchMarks(client: client, clip: clip)
      }
    }
    if pending != nil { Text("观看状态已存本机，等待同步").font(.caption) }
    if let warning = marks.warnings[client.address + clip.id] { Text(warning).font(.caption) }
  }
}

// Freeze membership before confirming. A later scan cannot add new episodes
// to an operation that was queued while disconnected.
enum OfflineScope: String, CaseIterable {
  case season = "本季"
  case series = "整部剧"
  case before = "此前各集"

  func includes(_ row: Clip, relativeTo clip: Clip) -> Bool {
    guard !clip.workKey.isEmpty, row.workKey == clip.workKey,
      row.libraryID == clip.libraryID, !row.episode.isEmpty
    else { return false }
    switch self {
    case .season: return row.season == clip.season
    case .series: return true
    case .before:
      guard let season = Int(clip.season), let episode = Int(clip.episode),
        let otherSeason = Int(row.season), let otherEpisode = Int(row.episode)
      else { return false }
      return (otherSeason, otherEpisode) < (season, episode)
    }
  }
}

struct BatchMarks: View {
  let client: PlaybackClient
  let clip: Clip
  @Environment(\.dismiss) private var dismiss
  @State private var scope = OfflineScope.season
  @State private var rows = [Clip]()
  @State private var ready = false
  @State private var failed = false
  @State private var watched = true

  var body: some View {
    NavigationStack {
      let matches = rows.filter { scope.includes($0, relativeTo: clip) }
      List {
        Section {
          MediaSettingRow("范围") {
            MediaChoiceGroup(
              "范围", selection: $scope, options: OfflineScope.allCases.map { ($0, $0.rawValue) })
          }
          MediaSettingRow("状态") {
            MediaChoiceGroup("状态", selection: $watched, options: [(true, "已看"), (false, "未看")])
          }
        } footer: {
          Text("仅更改下列已缓存或已下载的版本。标记会清除续播位置，不会删除文件。")
        }
        if failed {
          MediaNotice("无法读取离线资料，请重新打开。", .error)
        } else if !ready {
          MediaLoading()
        } else if matches.isEmpty {
          MediaInlineState("没有匹配的离线资料", icon: "magnifyingglass")
        }
        ForEach(matches, id: \.id) { row in
          VStack(alignment: .leading) {
            Text(row.display)
            Text(URL(fileURLWithPath: row.path).lastPathComponent).font(.caption)
          }
        }
      }.navigationTitle("批量标记").toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button("确认（\(matches.count)）") { save(matches) }.disabled(matches.isEmpty || !ready)
        }
      }.task { await load() }
    }.frame(minWidth: 310, minHeight: 380)
  }

  private func load() async {
    do {
      rows = try await candidates(store: DownloadStore.shared)
      ready = true
    } catch { failed = true }
  }

  func candidates(store: DownloadStore?) async throws -> [Clip] {
    var all = [clip.id: clip]
    if let mirror = LibraryMirror.shared {
      for row in try await mirror.episodes(client.address, relativeTo: clip) { all[row.id] = row }
    }
    if let store {
      var offset = 0
      while true {
        let page = try store.rows(client.address, offset: offset)
        for row in page where row.ready {
          if let entry = row.clip, OfflineScope.series.includes(entry, relativeTo: clip) {
            all[entry.id] = entry
          }
        }
        if page.count < 50 { break }
        offset += 50
        await Task.yield()
        try Task.checkCancellation()
      }
    }
    return all.values.sorted { $0.path.localizedStandardCompare($1.path) == .orderedAscending }
  }

  private func save(_ rows: [Clip]) {
    let marks = OfflineMarks.shared
    marks.markCopies(rows, address: client.address, watched: watched)
    dismiss()
    Task { await marks.flush(client) }
  }
}
