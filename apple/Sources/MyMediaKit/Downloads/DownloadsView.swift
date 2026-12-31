import ImageIO
import MyMediaUI
import SwiftUI

struct DownloadsView: View {
  let client: PlaybackClient
  let store: DownloadStore
  var embedded = false
  var selection: [String] = []
  @State private var showingAll = false
  private var focused: Bool { !showingAll && !selection.isEmpty }
  private var single: Bool { focused && selection.count == 1 }
  @State private var rows: [OfflineCopy] = []
  @State private var search = ""
  @State var filters = DownloadFilters()
  @State private var loading = true
  #if os(iOS)
    @State private var searching = false
    @FocusState private var searchFocused: Bool
  #endif
  @State private var offset = 0
  @State private var more = false
  @State private var batchCopy: OfflineCopy?
  @State private var storage = false
  @State private var removing: OfflineCopy?
  @Environment(\.dismiss) private var dismiss

  private var request: PageRequest {
    let query = Query(
      address: client.address, selection: focused ? selection : [], search: search, filters: filters
    )
    return PageRequest(query: query, offset: offset, revision: store.revision)
  }

  var body: some View {
    NavigationStack {
      Group {
        #if os(macOS)
          desktop
        #else
          phone
        #endif
      }
      .onChange(of: request.query) { offset = 0 }
      .task(id: request) { [request] in
        loading = true
        do {
          let page = try await store.downloadPage(request)
          guard request == self.request else { return }
          let result = Self.visiblePage(page, at: request.offset)
          if result.offset != offset {
            offset = result.offset
            return
          }
          rows = result.rows
          more = result.more
          loading = false
          if focused && rows.isEmpty && store.message.isEmpty { dismiss() }
        } catch is CancellationError {
          return
        } catch {
          loading = false
          store.message = "无法读取本机下载"
        }
      }
      .confirmationDialog(
        "只移除本机文件，NAS 原片保持不变。",
        isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
        presenting: removing
      ) { row in
        Button(row.ready ? "移除本地副本" : "取消下载", role: .destructive) {
          if !row.ready {
            Task { await store.cancelDownload(row) }
          } else {
            removeCopy(row)
          }
        }
      }
    }
    #if os(macOS)
      .frame(
        minWidth: embedded ? nil : 380, idealWidth: embedded ? nil : 540, maxWidth: .infinity,
        minHeight: embedded ? nil : 280, idealHeight: embedded ? nil : 320, maxHeight: .infinity
      )
      .mediaPanelTheme()
    #else
      .frame(minWidth: 300, minHeight: single ? 252 : 400)
      .presentationDetents(single ? [.height(282), .large] : [.large])
    #endif
  }

}

extension DownloadsView {
  private var allDownloads: some View {
    Button("全部下载") {
      offset = 0
      search = ""
      filters = DownloadFilters()
      showingAll = true
    }
  }

  @ViewBuilder private var emptyState: some View {
    if rows.isEmpty && store.message.isEmpty && !focused {
      DownloadEmptyState(search: $search, filters: $filters, loading: loading)
    }
  }

  @ViewBuilder private var filterSummary: some View {
    if !focused && filters != DownloadFilters() {
      DownloadFilterSummary(filters: $filters).padding(.horizontal, embedded ? 24 : 16)
    }
  }

  private var sections: (pending: [OfflineCopy], available: [OfflineCopy]) {
    let available = rows.filter { store.playableCopy($0) }
    let keys = Set(available.map(\.key))
    return (rows.filter { !keys.contains($0.key) }, available)
  }

  #if os(iOS)
    private var phone: some View {
      let (pending, available) = sections
      return VStack(spacing: 0) {
        if searching {
          MediaSearchField("搜索下载", text: $search, focus: $searchFocused)
            .padding(.horizontal, 20).padding(.vertical, 8)
            .onAppear { searchFocused = true }
        }
        filterSummary
        List {
          if !store.message.isEmpty { MediaNotice(store.message, .warning) }
          phoneSection("下载任务", items: pending, playable: false)
          phoneSection("已下载", items: available, playable: true)
          MediaPager(offset: $offset, more: more, pageSize: 50)
        }
        .listStyle(.plain)
        .overlay { emptyState }
        .scrollDismissesKeyboard(.immediately)
      }
      .navigationTitle(single ? "下载详情" : focused ? "本次下载" : "下载")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        if !embedded {
          ToolbarItem(placement: .cancellationAction) {
            Button("关闭", systemImage: "xmark") { dismiss() }
          }
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
          if focused {
            allDownloads
          } else {
            Button(
              searching ? "结束搜索" : "搜索下载", systemImage: searching ? "checkmark" : "magnifyingglass"
            ) {
              searching.toggle()
              if !searching { search = "" }
            }
            DownloadFilterMenu(filters: $filters)
            Button("存储管理", systemImage: "internaldrive") { storage = true }
          }
        }
      }
      .mediaSheet(isPresented: $storage) {
        DownloadStorage(store: store, server: client.address)
      }
      .sheet(item: $batchCopy) { row in
        if let clip = row.clip { BatchMarks(client: client, clip: clip) }
      }
    }

    @ViewBuilder private func phoneSection(_ title: String, items: [OfflineCopy], playable: Bool)
      -> some View
    {
      if !items.isEmpty {
        Section {
          ForEach(items, id: \.key) { row in
            PhoneDownloadRow(
              client: client, store: store, row: row, playable: playable,
              queue: { queue(for: $0, from: rows) }, batch: { batchCopy = row },
              remove: { removing = row }
            )
            .listRowInsets(EdgeInsets(top: 10, leading: 20, bottom: 10, trailing: 12))
            .listRowSeparator(.hidden)
          }
        } header: {
          HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(title).font(.title3.bold()).foregroundStyle(Color.primary)
            if !single && offset == 0 && !more {
              Text(items.count.formatted()).font(.subheadline).foregroundStyle(Color.secondary)
            }
          }.textCase(nil).accessibilityElement(children: .combine)
        }
        .listSectionSeparator(.hidden)
      }
    }
  #else
    @ViewBuilder private var desktop: some View {
      if embedded {
        downloadContent.mediaPage().navigationTitle("下载")
          .searchable(text: $search, placement: .toolbar, prompt: "搜索下载")
          .toolbar { DownloadFilterMenu(filters: $filters) }
      } else {
        VStack(spacing: 0) {
          HStack(spacing: 12) {
            MediaHeading(focused ? "本次下载" : "下载")
            Spacer()
            if focused {
              allDownloads
            } else {
              MediaSearchField("搜索下载", text: $search).frame(maxWidth: 180)
              DownloadFilterMenu(filters: $filters)
            }
            PanelCloseButton(title: "关闭下载") { dismiss() }
          }.padding(16)
          Divider()
          downloadContent
        }
      }
    }

    private var downloadContent: some View {
      VStack(spacing: 0) {
        filterSummary
        downloadList.overlay { emptyState }
      }
    }

    private var downloadList: some View {
      let (pending, available) = sections
      return ScrollView {
        LazyVStack(alignment: .leading, spacing: 18) {
          if !store.message.isEmpty { MediaNotice(store.message, .warning) }
          if !pending.isEmpty {
            MediaHeading("下载任务")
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
                  MediaProgress(Double(row.received) / Double(row.size), label: "下载进度")
                }
                if !row.problem.isEmpty {
                  problem(row)
                } else if !row.queued && !store.running(row) {
                  MediaInlineState(
                    row.ready ? "本机文件不可用" : "已暂停",
                    icon: row.ready ? "exclamationmark.circle" : "pause.circle", warning: row.ready)
                }
                controls(row)
              }.mediaCard()
            }
          }
          if !available.isEmpty {
            HStack(spacing: 8) {
              Text("已下载").mediaSectionTitle()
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
          MediaPager(offset: $offset, more: more, pageSize: 50)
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
        if let clip = row.playbackClip { downloadTile(row, clip: clip) }
      }
    }

    private func downloadTile(_ row: OfflineCopy, clip: Clip) -> some View {
      HStack(spacing: 10) {
        PlaybackLink {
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
        }.buttonStyle(MediaCardButtonStyle()).accessibilityLabel("播放 " + row.title)
          .accessibilityValue(ClipProgress(item: clip).label).help(row.title)
        Menu {
          OfflineMarkButton(
            client: client, clip: clip, copy: row, batchAction: { batchCopy = row })
          Divider()
          Button("移除本地副本", systemImage: "trash", role: .destructive) { removing = row }
            .disabled(store.running(row))
        } label: {
          Label("更多操作", systemImage: "ellipsis.circle").labelStyle(.iconOnly)
        }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("更多操作")
      }.mediaCard()
        .mediaSheet(
          isPresented: Binding(
            get: { batchCopy?.key == row.key }, set: { if !$0 { batchCopy = nil } })
        ) {
          BatchMarks(client: client, clip: clip).mediaPanelTheme()
        }
    }
  #endif

  func removeCopy(_ row: OfflineCopy) {
    do { try store.remove(row) } catch { store.message = "请停止播放或暂停下载后再移除" }
  }

  func queue(for clip: Clip, from rows: [OfflineCopy]) -> [Clip] {
    guard !clip.series.isEmpty else { return [clip] }
    let all = (try? store.allCopies(client.address)) ?? rows
    let episodes = all.compactMap { copy -> Clip? in
      guard let item = copy.playbackClip, item.libraryID == clip.libraryID,
        item.series == clip.series, item.workKey == clip.workKey, store.localFile(copy) != nil
      else { return nil }
      return item
    }
    return DownloadedWork.ordered(episodes)
  }

  private func problem(_ row: OfflineCopy) -> some View {
    MediaInlineState(
      row.problem, icon: row.queued ? "clock.arrow.circlepath" : "exclamationmark.circle",
      warning: true)
  }

  private func controls(_ row: OfflineCopy) -> some View {
    HStack {
      if row.received > 0 {
        Text(ByteCountFormatter.string(fromByteCount: row.received, countStyle: .file)).font(
          .caption)
      }
      if store.running(row) {
        if store.speed(row) > 0 {
          Text(
            ByteCountFormatter.string(fromByteCount: Int64(store.speed(row)), countStyle: .file)
              + "/s"
          ).font(.caption)
        } else {
          Text(store.phase(row).rawValue).font(.caption).foregroundStyle(.secondary)
        }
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
    }.buttonStyle(MediaButtonStyle(.inline))
  }
}
