import ImageIO
import SwiftUI

struct DownloadButton: View {
  let client: PlaybackClient
  let clip: Clip
  let episodes: [Clip]
  var compact = false
  @State private var selecting = false
  @State private var managing = false
  @State private var submitted = false
  var body: some View {
    if let store = DownloadStore.shared {
      Button {
        selecting = true
      } label: {
        if compact {
          CinemaCircle(title: "下载到本机", icon: "arrow.down.to.line")
        } else {
          Label("下载到本机", systemImage: "arrow.down.circle")
        }
      }
      .disabled(!clip.playable)
      .sheet(
        isPresented: $selecting,
        onDismiss: {
          managing = submitted
          submitted = false
        },
        content: {
          DownloadSelection(clip: clip, episodes: episodes) { selected in
            store.enqueue(selected, server: client.address)
            submitted = true
          }
        }
      )
      .sheet(isPresented: $managing) { DownloadsView(client: client, store: store) }
    }
  }
}

struct DownloadSelection: View {
  let clip: Clip
  let episodes: [Clip]
  let submit: ([Clip]) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var selected = Set<String>()
  var rows: [Clip] { (episodes.isEmpty ? [clip] : episodes).filter(\.playable) }

  static func versions(_ rows: [Clip], preferred: Clip) -> Set<String> {
    var seen = Set<String>()
    var result = Set<String>()
    for row in [preferred] + rows where row.playable {
      let group = row.episode.isEmpty ? row.id : row.season + "-" + row.episode
      if seen.insert(group).inserted { result.insert(row.id) }
    }
    return result
  }

  var body: some View {
    NavigationStack {
      List {
        Section {
          Button("仅当前版本") { selected = [clip.id] }
          if !clip.episode.isEmpty && !episodes.isEmpty {
            Button("整季") {
              selected = Self.versions(rows.filter { $0.season == clip.season }, preferred: clip)
            }
          }
          if rows.count > 1 {
            Button("整部作品") { selected = Self.versions(rows, preferred: clip) }
          }
        } footer: {
          if !clip.episode.isEmpty && episodes.isEmpty { Text("尚未取得分集列表，暂时只能下载当前版本。") }
          Text("批量选择默认每集一个版本。可逐项调整，只下载能在本机直接播放的原文件。")
        }
        ForEach(rows, id: \.id) { item in
          Button {
            if !selected.insert(item.id).inserted { selected.remove(item.id) }
          } label: {
            Label(
              URL(fileURLWithPath: item.path).lastPathComponent,
              systemImage: selected.contains(item.id) ? "checkmark.circle.fill" : "circle")
          }
        }
      }.navigationTitle("选择下载版本")
        .toolbar {
          ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
          ToolbarItem(placement: .confirmationAction) {
            Button("下载（\(selected.count)）") {
              let clips = rows.filter { selected.contains($0.id) }
              dismiss()
              submit(clips)
            }.disabled(selected.isEmpty)
          }
        }
    }.onAppear { selected = [clip.id] }.frame(minWidth: 300, minHeight: 360)
  }
}

struct DownloadsView: View {
  let client: PlaybackClient
  let store: DownloadStore
  var embedded = false
  @State private var rows: [OfflineCopy] = []
  @State private var search = ""
  @State private var offset = 0
  @State private var more = false
  @State private var removing: OfflineCopy?
  @Environment(\.dismiss) private var dismiss
  @AppStorage("removeWatchedDownloads") private var automatic = false

  var body: some View {
    NavigationStack {
      List {
        Section {
          if let free = store.available {
            Text("本机可用 " + ByteCountFormatter.string(fromByteCount: free, countStyle: .file))
          }
          Toggle("看完后自动移除本地副本", isOn: $automatic)
          if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
        }
        if rows.isEmpty { Text("没有匹配的下载").foregroundStyle(.secondary) }
        ForEach(rows, id: \.key) { row in
          VStack(alignment: .leading, spacing: 8) {
            if let file = store.localFile(row), let clip = row.clip {
              NavigationLink {
                PlayerScreen(
                  client: client, clip: clip,
                  episodes: rows.filter {
                    store.localFile($0) != nil && $0.clip?.series == clip.series
                      && $0.clip?.libraryID == clip.libraryID
                  }.compactMap(\.clip), mode: "auto")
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
                    Text(row.watched ? "已看" : "本地播放 · " + clockText(row.position)).font(.caption)
                    Text(clip.summary).lineLimit(2).font(.caption)
                  }
                }.id(file)
              }
            } else {
              Text(row.title)
              if row.size > 0 { ProgressView(value: Double(row.received), total: Double(row.size)) }
              if !row.problem.isEmpty {
                Text(row.problem).font(.caption).foregroundStyle(.secondary)
              }
            }
            if let clip = row.clip {
              Text(URL(fileURLWithPath: clip.path).lastPathComponent).font(.caption)
            }
            if let clip = row.clip, store.localFile(row) != nil {
              OfflineMarkButton(client: client, clip: clip, copy: row)
            }
            controls(row)
          }
        }
        if offset > 0 { Button("上一页") { offset -= 50 } }
        if more { Button("下一页") { offset += 50 } }
      }.navigationTitle("本机下载")
        .searchable(text: $search, prompt: "搜索本机副本")
        .toolbar { if !embedded { Button("完成") { dismiss() } } }
        .onChange(of: search) { offset = 0 }
        .task(id: [search, String(offset), String(store.revision)]) {
          do {
            let page = try store.rows(
              client.address, search: search, offset: offset, lookAhead: true)
            if page.isEmpty && offset > 0 {
              offset -= 50
              return
            }
            rows = Array(page.prefix(50))
            more = page.count > 50
          } catch {
            store.message = "无法读取本机下载"
          }
        }
        .confirmationDialog(
          "只移除本机文件，NAS 原片保持不变。",
          isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
          presenting: removing
        ) { row in
          Button("移除本地副本", role: .destructive) {
            do { try store.remove(row) } catch { store.message = "请停止播放或暂停下载后再移除" }
          }
        }
    }.frame(minWidth: 300, minHeight: 400)
  }

  private func controls(_ row: OfflineCopy) -> some View {
    HStack {
      Text(ByteCountFormatter.string(fromByteCount: row.received, countStyle: .file)).font(.caption)
      if store.active == row.key {
        Text(
          ByteCountFormatter.string(fromByteCount: Int64(store.bytesPerSecond), countStyle: .file)
            + "/s"
        ).font(.caption)
      } else if row.queued {
        Text("排队中").font(.caption)
      }
      Spacer()
      if row.queued {
        Button("暂停") { store.pause(row) }
      } else if let clip = row.clip, store.localFile(row) == nil {
        Button("继续") { store.enqueue([clip], server: client.address) }
      }
      Button(row.ready ? "移除" : "取消", role: .destructive) { removing = row }
        .disabled(store.active == row.key)
    }.buttonStyle(.borderless)
  }
}
