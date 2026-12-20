import ImageIO
import SwiftUI

struct DownloadsView: View {
  let client: PlaybackClient
  let store: DownloadStore
  var embedded = false
  @State private var rows: [OfflineCopy] = []
  @State private var search = ""
  @State private var offset = 0
  @State private var more = false
  @State private var batchCopy: OfflineCopy?
  @State private var storage = false
  @State private var removing: OfflineCopy?
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      Group {
        #if os(macOS)
          desktop
        #else
          List {

            if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
            ForEach(rows, id: \.key) { row in
              VStack(alignment: .leading, spacing: 8) {
                if let file = store.localFile(row), let clip = row.clip {
                  NavigationLink {
                    PlayerScreen(
                      client: client, clip: clip,
                      episodes: queue(for: clip, from: rows), mode: "auto", exactVersion: true)
                  } label: {
                    HStack {
                      if let data = row.poster,
                        let image = CGImageSourceCreateWithData(data as CFData, nil),
                        let poster = CGImageSourceCreateImageAtIndex(image, 0, nil)
                      {
                        Image(decorative: poster, scale: 1).resizable().scaledToFit().frame(
                          width: 64, height: 80)
                      }
                      VStack(alignment: .leading) {
                        Text(row.title)
                        Text(row.watched ? "已看" : "本地播放 · " + clockText(row.position)).font(
                          .caption)
                        Text(clip.summary).lineLimit(2).font(.caption)
                      }
                    }.id(file)
                  }
                } else {
                  HStack {
                    Text(row.title).font(.headline).lineLimit(2)
                    Spacer()
                    if row.size > 0 {
                      Text(
                        (Double(row.received) / Double(row.size)).formatted(
                          .percent.precision(.fractionLength(0)))
                      )
                      .monospacedDigit().foregroundStyle(.secondary)
                    }
                  }
                  if row.size > 0 {
                    ProgressView(value: Double(row.received), total: Double(row.size))
                  }
                  if !row.problem.isEmpty {
                    Text(row.problem).font(.caption).foregroundStyle(.secondary)
                  }
                }

                if let clip = row.clip, store.localFile(row) != nil {
                  OfflineMarkButton(client: client, clip: clip, copy: row)
                }
                controls(row)
              }.padding(.vertical, 8).help(
                row.clip.map { URL(fileURLWithPath: $0.path).lastPathComponent } ?? row.title)
            }
            if offset > 0 { Button("上一页") { offset -= 50 } }
            if more { Button("下一页") { offset += 50 } }
          }
          .mediaPage().navigationTitle("下载")
          .searchable(text: $search, prompt: "搜索本机副本")
          .toolbar {
            Button("存储管理", systemImage: "internaldrive") { storage = true }
            if !embedded { Button("完成") { dismiss() } }
          }
          .sheet(isPresented: $storage) { DownloadStorage(store: store, server: client.address) }
        #endif
      }
      .overlay {
        if rows.isEmpty && store.message.isEmpty {
          if search.isEmpty {
            ContentUnavailableView(
              "暂无下载", systemImage: "arrow.down.circle",
              description: Text("在影片详情页点下载，即可在这里离线观看。"))
          } else {
            ContentUnavailableView.search(text: search)
          }
        }
      }
      .onChange(of: search) { offset = 0 }
      .task(id: [search, String(offset), String(store.revision)]) {
        do {
          let page = try store.rows(
            client.address, search: search, offset: offset, lookAhead: true)
          let result = Self.visiblePage(page, at: offset)
          if result.offset != offset {
            offset = result.offset
            return
          }
          rows = result.rows
          more = result.more
        } catch {
          store.message = "无法读取本机下载"
        }
      }
      .confirmationDialog(
        "只移除本机文件，NAS 原片保持不变。",
        isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
        presenting: removing
      ) { row in
        Button("移除本地副本", role: .destructive) { removeCopy(row) }
      }
    }
    #if os(macOS)
      .frame(
        minWidth: embedded ? nil : 380, idealWidth: embedded ? nil : 540, maxWidth: .infinity,
        minHeight: embedded ? nil : 280, idealHeight: embedded ? nil : 320, maxHeight: .infinity
      )
      .mediaPanelTheme()
    #else
      .frame(minWidth: 300, minHeight: 400)
    #endif
  }

}

extension DownloadsView {
  #if os(macOS)
    @ViewBuilder private var desktop: some View {
      if embedded {
        downloadContent.mediaPage().navigationTitle("下载")
          .searchable(text: $search, placement: .toolbar, prompt: "搜索下载")
      } else {
        VStack(spacing: 0) {
          HStack(spacing: 12) {
            Button("关闭", systemImage: "xmark") { dismiss() }.labelStyle(.iconOnly)
              .buttonStyle(.plain).keyboardShortcut(.cancelAction).help("关闭")
            Text("下载").font(.title2.bold())
            Spacer()
            HStack {
              Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
              TextField("搜索下载", text: $search).textFieldStyle(.plain)
            }.padding(8).frame(width: 180).background(
              .primary.opacity(0.06), in: .rect(cornerRadius: 8))
          }.padding(16)
          Divider()
          downloadContent
        }
      }
    }

    private var downloadContent: some View {
      let available = rows.filter { $0.clip != nil && store.localFile($0) != nil }
      let keys = Set(available.map(\.key))
      let pending = rows.filter { !keys.contains($0.key) }
      return ScrollView {
        LazyVStack(alignment: .leading, spacing: 18) {
          if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
          if !pending.isEmpty {
            Text("下载任务").font(.title2.bold())
            ForEach(pending, id: \.key) { row in
              VStack(alignment: .leading, spacing: 9) {
                HStack {
                  Text(row.title).font(.headline).lineLimit(2)
                  Spacer()
                  if row.size > 0 {
                    Text(
                      (Double(row.received) / Double(row.size)).formatted(
                        .percent.precision(.fractionLength(0)))
                    )
                    .monospacedDigit()
                  }
                }
                if row.size > 0 {
                  ProgressView(value: Double(row.received), total: Double(row.size))
                }
                if !row.problem.isEmpty {
                  Text(row.problem).foregroundStyle(.secondary)
                } else if !row.queued && !store.running(row) {
                  Text(row.ready ? "本机文件不可用" : "已暂停").foregroundStyle(.secondary)
                }
                controls(row)
              }.padding(16).background(.primary.opacity(0.05), in: .rect(cornerRadius: 14))
            }
          }
          if !available.isEmpty {
            HStack(spacing: 8) {
              Text("已下载").font(.headline)
              if offset == 0 && !more {
                Text(available.count.formatted()).foregroundStyle(.secondary).monospacedDigit()
              }
            }
            if embedded {
              LazyVGrid(
                columns: [GridItem(.adaptive(minimum: 300), spacing: 14)], spacing: 14
              ) {
                downloadedRows(available)
              }
            } else {
              downloadedRows(available)
            }
          }
          HStack {
            if offset > 0 { Button("上一页") { offset -= 50 } }
            Spacer()
            if more { Button("下一页") { offset += 50 } }
          }
        }.padding(embedded ? 24 : 16)
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder private func downloadPoster(_ row: OfflineCopy) -> some View {
      if let data = row.poster,
        let image = CGImageSourceCreateWithData(data as CFData, nil),
        let poster = CGImageSourceCreateThumbnailAtIndex(
          image, 0,
          [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: 192,
          ] as CFDictionary)
      {
        Image(decorative: poster, scale: 1).resizable().scaledToFill()
      } else {
        Image(systemName: "film").font(.largeTitle).foregroundStyle(.secondary)
      }

    }
    private func downloadedRows(_ available: [OfflineCopy]) -> some View {
      ForEach(available, id: \.key) { row in
        if let clip = row.clip { downloadTile(row, clip: clip) }
      }
    }

    private func downloadTile(_ row: OfflineCopy, clip: Clip) -> some View {
      HStack(spacing: 10) {
        NavigationLink {
          PlayerScreen(
            client: client, clip: clip, episodes: queue(for: clip, from: rows), mode: "auto",
            exactVersion: true)
        } label: {
          HStack(spacing: 12) {
            Rectangle().fill(.primary.opacity(0.06)).frame(width: 56, height: 84)
              .overlay { downloadPoster(row) }.clipShape(.rect(cornerRadius: 8))
            VStack(alignment: .leading, spacing: 5) {
              Text(clip.series.isEmpty ? row.title : clip.series).font(.headline).lineLimit(2)
              Text(row.downloadCaption).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
              Text(row.watched ? "已看" : row.position > 0 ? "已播放 " + clockText(row.position) : "未看")
                .font(.caption).foregroundStyle(.secondary)
            }.frame(maxWidth: .infinity, alignment: .leading)
            Image(systemName: "play.fill").foregroundStyle(.tint)
              .frame(width: 32, height: 32).background(.tint.opacity(0.12), in: Circle())
          }.contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel("播放 " + row.title).help(row.title)
        Menu {
          OfflineMarkButton(
            client: client, clip: clip, copy: row, batchAction: { batchCopy = row })
          Divider()
          Button("移除本地副本", systemImage: "trash", role: .destructive) { removing = row }
            .disabled(store.running(row))
        } label: {
          Label("更多操作", systemImage: "ellipsis.circle").labelStyle(.iconOnly)
        }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("更多操作")
      }.padding(12).background(.primary.opacity(0.045), in: .rect(cornerRadius: 14))
        .sheet(
          isPresented: Binding(
            get: { batchCopy?.key == row.key }, set: { if !$0 { batchCopy = nil } })
        ) {
          BatchMarks(client: client, clip: clip).mediaPanelTheme()
        }
    }
  #endif

  struct Page {
    let rows: [OfflineCopy]
    let more: Bool
    let offset: Int
  }

  static func visiblePage(_ page: [OfflineCopy], at offset: Int) -> Page {
    let start = page.isEmpty ? max(0, offset - 50) : offset
    return Page(rows: Array(page.prefix(50)), more: page.count > 50, offset: start)
  }

  func removeCopy(_ row: OfflineCopy) {
    do { try store.remove(row) } catch { store.message = "请停止播放或暂停下载后再移除" }
  }

  func queue(for clip: Clip, from rows: [OfflineCopy]) -> [Clip] {
    guard !clip.series.isEmpty else { return [clip] }
    let all = (try? store.allCopies(client.address)) ?? rows
    return all.compactMap { copy -> Clip? in
      guard let item = copy.clip, item.libraryID == clip.libraryID,
        item.series == clip.series, item.workKey == clip.workKey, store.localFile(copy) != nil
      else { return nil }
      var result = item
      if copy.watched || copy.position > 0 {
        result.progress.watched = copy.watched
        result.progress.position = copy.position
      }
      return result
    }.sorted { lhs, rhs in
      let left = (Int(lhs.season) ?? 0, Int(lhs.episode) ?? 0)
      let right = (Int(rhs.season) ?? 0, Int(rhs.episode) ?? 0)
      return left < right
    }
  }

  private func controls(_ row: OfflineCopy) -> some View {
    HStack {
      Text(ByteCountFormatter.string(fromByteCount: row.received, countStyle: .file)).font(.caption)
      if store.running(row) {
        Text(
          ByteCountFormatter.string(fromByteCount: Int64(store.speed(row)), countStyle: .file)
            + "/s"
        ).font(.caption)
      } else if row.queued {
        Button(row.priority > 0 ? "已优先" : "优先下载") { store.prioritize(row) }.font(.caption)
      }
      Spacer()
      if row.queued {
        Button("暂停") { store.pause(row) }
      } else if let clip = row.clip, store.localFile(row) == nil {
        Button(row.ready && row.needsConversion ? "更新为兼容副本" : "继续") {
          store.enqueue([clip], server: client.address)
        }
      }
      Button(row.ready ? "移除" : "取消", role: .destructive) { removing = row }
        .disabled(store.running(row))
    }.buttonStyle(.borderless)
  }
}

extension OfflineCopy {
  var downloadCaption: String {
    let bytes = ByteCountFormatter.string(fromByteCount: received, countStyle: .file)
    guard let clip, !clip.episode.isEmpty, !clip.series.isEmpty else { return bytes }
    let episode = clip.season.isEmpty ? "第 \(clip.episode) 集" : "S\(clip.season) E\(clip.episode)"
    return episode + " · " + bytes
  }
}
