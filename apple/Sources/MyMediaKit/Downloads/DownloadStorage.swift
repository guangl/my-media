import MyMediaUI
import SwiftData
import SwiftUI

struct DownloadedWork: Identifiable {
  let clip: Clip
  let episodes: [Clip]
  var id: String { clip.id }

  private struct Key: Hashable {
    let library: String
    let work: String
    let series: String
    let movie: String

    init(_ clip: Clip) {
      library = clip.libraryID
      work = clip.workKey
      series = clip.series
      movie = series.isEmpty ? clip.id : ""
    }
  }

  static func ordered(_ clips: [Clip]) -> [Clip] {
    clips.sorted { lhs, rhs in
      let left = (Int(lhs.season) ?? 0, Int(lhs.episode) ?? 0)
      let right = (Int(rhs.season) ?? 0, Int(rhs.episode) ?? 0)
      return left < right
    }
  }

  static func grouped(_ clips: [Clip]) -> [Self] {
    let groups = Dictionary(grouping: clips, by: Key.init)
    var seen = Set<Key>()
    return clips.compactMap { item in
      let key = Key(item)
      guard seen.insert(key).inserted, let group = groups[key] else { return nil }
      let episodes = ordered(group)
      let next =
        group.first { !$0.shelfTime.isEmpty }
        ?? episodes.first { !$0.progress.watched } ?? episodes.first ?? item
      return Self(clip: next, episodes: episodes)
    }
  }
}

extension DownloadStore {
  func rows(
    _ server: String, search: String = "", offset: Int = 0, lookAhead: Bool = false,
    selection: [String] = []
  ) throws -> [OfflineCopy] {
    let all = selection.isEmpty
    var request = FetchDescriptor<OfflineCopy>(
      predicate: #Predicate {
        $0.server == server && (all || selection.contains($0.item))
          && (search.isEmpty || $0.title.localizedStandardContains(search))
      },
      sortBy: [
        SortDescriptor(\.priority, order: .reverse), SortDescriptor(\.title),
        SortDescriptor(\.item),
      ])
    request.fetchLimit = lookAhead ? 51 : 50
    request.fetchOffset = offset
    return try context.fetch(request)
  }

  func lookup(_ server: String, item: String) throws -> OfflineCopy? {
    var request = FetchDescriptor<OfflineCopy>(
      predicate: #Predicate {
        $0.server == server && $0.item == item
      })
    request.fetchLimit = 1
    return try context.fetch(request).first
  }

  func offlineWorks(_ server: String) throws -> [DownloadedWork] {
    let items = try allCopies(server).compactMap { copy -> Clip? in
      guard isDownloaded(copy), var clip = copy.playbackClip, clip.id == copy.item else {
        return nil
      }
      // The saved remote source can be offline even though this file is playable.
      clip.playable = true
      return clip
    }
    return DownloadedWork.grouped(items)
  }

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

struct StorageWork: Identifiable {
  let id: [String]
  let copies: [OfflineCopy]
  var title: String { id.last ?? "" }
  var bytes: Int64 { copies.reduce(0) { $0 + $1.received } }

  static func grouped(_ copies: [OfflineCopy]) -> [Self] {
    let groups = Dictionary(grouping: copies) { row in
      guard let clip = row.clip else { return [row.item] }
      return [clip.libraryID, clip.workKey, clip.series.isEmpty ? clip.title : clip.series]
    }
    let sizes = groups.mapValues { rows in rows.reduce(0) { $0 + $1.received } }
    return groups.map { Self(id: $0.key, copies: $0.value) }.sorted { lhs, rhs in
      let left = sizes[lhs.id, default: 0]
      let right = sizes[rhs.id, default: 0]
      return left == right ? lhs.id.lexicographicallyPrecedes(rhs.id) : left > right
    }
  }
}

struct DownloadSpace {
  let used: Int64
  let watched: Set<UUID>
  let reclaimable: Int64

  @MainActor init(_ copies: [OfflineCopy], store: DownloadStore) {
    used = copies.reduce(0) { $0 + $1.received }
    let eligible = copies.filter { store.removable($0) }
    watched = Set(eligible.map(\.key))
    reclaimable = eligible.reduce(0) { $0 + $1.received }
  }
}

struct DownloadStorage: View {
  let store: DownloadStore
  let server: String
  @Environment(\.dismiss) private var dismiss
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var tint
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var selected: Set<UUID> = []
  @State private var works = [StorageWork]()
  @State private var free: Int64?
  @State private var issue = ""

  private func bytes(_ value: Int64) -> String {
    value == 0 ? "0 KB" : ByteCountFormatter.string(fromByteCount: value, countStyle: .file)
  }

  var body: some View {
    let copies = works.flatMap(\.copies)
    let space = DownloadSpace(copies, store: store)
    return NavigationStack {
      ScrollView {
        VStack(spacing: works.isEmpty ? 32 : 24) {
          if !issue.isEmpty { MediaNotice(issue, .error) }
          if works.isEmpty && issue.isEmpty { empty }
          if issue.isEmpty || !works.isEmpty {
            summary(space)
            if !works.isEmpty { breakdown(space) }
          }
        }
        .padding(.horizontal, 20).padding(.vertical, 16)
      }
      .defaultScrollAnchor(works.isEmpty ? .center : .top, for: .alignment)
      .scrollBounceBehavior(.basedOnSize)
      .navigationTitle("存储管理")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("关闭", systemImage: "xmark") { dismiss() }
        }
      }
      .task(id: store.revision) {
        do {
          works = StorageWork.grouped(try store.allCopies(server))
          free = store.available
        } catch { issue = "无法读取本机下载" }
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
    #if os(iOS)
      .presentationDetents(
        typeSize.isAccessibilitySize || works.count > 2 ? [.large] : [.medium, .large]
      )
    #endif
  }

  private var empty: some View {
    let color = MediaPalette.fill(tint, scheme: scheme)
    return VStack(spacing: 8) {
      ZStack {
        ForEach([-1.0, 1.0], id: \.self) { side in
          RoundedRectangle(cornerRadius: 10)
            .fill(color.opacity(0.34).gradient).frame(width: 46, height: 60)
            .rotationEffect(.degrees(side * 16)).offset(x: side * 29, y: 1)
        }
        RoundedRectangle(cornerRadius: 12)
          .fill(color.gradient).frame(width: 54, height: 70)
          .shadow(color: color.opacity(0.26), radius: 10, y: 4)
          .overlay {
            Image(systemName: "play.fill")
              .font(.title2)
              .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
              .foregroundStyle(MediaPalette.ink(for: tint, scheme: scheme))
          }
      }
      .frame(height: 88).accessibilityHidden(true)
      Text("还没有下载视频").font(.title3.bold()).padding(.top, 4)
      Text("下载后，可以在这里清理看过的视频。")
        .font(.subheadline).foregroundStyle(.primary.opacity(0.7))
    }
    .multilineTextAlignment(.center).frame(maxWidth: .infinity)
  }

  private func summary(_ space: DownloadSpace) -> some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(spacing: 16)) : AnyLayout(HStackLayout(spacing: 0))
    return VStack(spacing: 16) {
      layout {
        metric("下载占用", value: space.used)
        if let free {
          Divider()
          metric("本机可用", value: free)
        }
      }.fixedSize(horizontal: false, vertical: true)
      if !space.watched.isEmpty {
        Button {
          selected = space.watched
        } label: {
          ViewThatFits(in: .horizontal) {
            Label("清理已看视频 · 可释放 \(bytes(space.reclaimable))", systemImage: "trash")
              .fixedSize()
            VStack(spacing: 4) {
              Text("清理已看视频")
              Text("可释放 \(bytes(space.reclaimable))").font(.footnote)
            }.padding(.vertical, 8)
          }.frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle())
      }
    }
    .padding(.vertical, 6).mediaCard()
  }

  private func metric(_ title: String, value: Int64) -> some View {
    VStack(spacing: 6) {
      Text(title).font(.subheadline).foregroundStyle(.primary.opacity(0.7))
      Text(bytes(value)).font(.title2.bold().monospacedDigit())
        .lineLimit(1).minimumScaleFactor(0.75)
    }.frame(maxWidth: .infinity).accessibilityElement(children: .combine)
  }

  private func breakdown(_ space: DownloadSpace) -> some View {
    LazyVStack(alignment: .leading, spacing: 0) {
      HStack(alignment: .firstTextBaseline, spacing: 8) {
        Text("作品占用").font(.headline)
        Text("\(works.count) 部").font(.subheadline).foregroundStyle(.secondary)
      }.accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
        .padding(.bottom, 6)
      ForEach(works) { work in
        if work.id != works.first?.id { Divider() }
        workRow(work, space: space).padding(.vertical, 14)
      }
    }
  }

  private func workRow(_ work: StorageWork, space: DownloadSpace) -> some View {
    let watched = space.watched.intersection(work.copies.map(\.key))
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
      : AnyLayout(HStackLayout(spacing: 10))
    return HStack(spacing: 8) {
      layout {
        VStack(alignment: .leading, spacing: 6) {
          Text(work.title).font(.body.weight(.medium)).lineLimit(2)
          Text(
            watched.isEmpty
              ? "\(work.copies.count) 个文件"
              : "\(work.copies.count) 个文件 · 可清理 \(watched.count) 个"
          )
          .font(.footnote).foregroundStyle(.primary.opacity(0.7))
        }.frame(maxWidth: .infinity, alignment: .leading)
        Text(bytes(work.bytes)).font(.subheadline.weight(.semibold).monospacedDigit())
          .fixedSize()
      }.accessibilityElement(children: .combine)
      if works.count > 1 && !space.watched.isEmpty {
        if watched.isEmpty {
          Color.clear.frame(width: 44, height: 1).accessibilityHidden(true)
        } else {
          Button {
            selected = watched
          } label: {
            Image(systemName: "trash").frame(width: 44, height: 44).contentShape(Rectangle())
          }.buttonStyle(MediaButtonStyle(.inline))
            .accessibilityLabel("清理《\(work.title)》的已看视频")
        }
      }
    }
  }
}
