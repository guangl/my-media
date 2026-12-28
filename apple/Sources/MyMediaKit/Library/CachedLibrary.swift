import MyMediaUI
import SwiftUI

struct CachedLibrary: View {
  let client: PlaybackClient
  let mirror: LibraryMirror
  @Environment(\.dismiss) private var dismiss
  @AppStorage("mirrorLimitMiB") private var capacity = 512
  @AppStorage("mirrorImageMiB") private var imageCapacity = 1024
  @State private var disk: Int64?
  @State private var status: MirrorStatus?
  @State private var rows: [Clip] = []
  @State private var query = ""
  @State var offset = 0
  @State private var revision = 0
  @State var action = ""
  @State private var confirmation = ""
  @State private var message = ""
  @State private var rejectedLimit: Int?
  @State private var busy = false
  @State private var compact = false
  @State private var showUsage = false
  var body: some View {
    Group {
      #if os(macOS)
        desktop.task(priority: .utility) { await mirror.prepareIndex(client.address) }
      #else
        NavigationStack {
          MediaSearchLayout("片名、演员、简介或路径", query: $query) {
            List {
              Section {
                if let status {
                  Text(
                    "已缓存 \(status.count) 项 · "
                      + ByteCountFormatter.string(
                        fromByteCount: Int64(status.size), countStyle: .file))
                  Text(
                    "已缓存 \(status.imageCount) 张图片 · "
                      + ByteCountFormatter.string(
                        fromByteCount: Int64(status.imageBytes), countStyle: .file))
                }
                if let disk {
                  Text(
                    "片库数据库和图片共占用 "
                      + ByteCountFormatter.string(fromByteCount: disk, countStyle: .file)
                      + "（全部服务器）"
                  ).font(.caption)
                }
                cacheLimit("图片上限", $imageCapacity, 8192)
                cacheLimit("资料上限", $capacity, 4096)
                feedback
                if busy { MediaLoading() }
                HStack {
                  Button("同步") { action = "同步" }
                  Button("重建索引") { confirmation = "重建索引" }.buttonStyle(MediaButtonStyle(.inline))
                  Button("清理缓存", role: .destructive) { confirmation = "清理缓存" }
                }.disabled(busy).buttonStyle(MediaButtonStyle(.inline))
              } footer: {
                Text("每台服务器分别计算容量。每轮同步最多补充 24 张图片，降低图片上限会优先移除旧图，资料超限时暂停同步。清理不会移除下载和待同步操作。")
              }
              entries
              pager
            }
          }.navigationTitle("媒体资料缓存").navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("完成") { dismiss() } }
        }
      #endif
    }.mediaPanelTheme()
      .onChange(of: imageCapacity, initial: true) {
        // Finish the disk update even when the user closes this sheet.
        Task {
          do {
            try await mirror.trimImages(limit: imageCapacity << 20)
            revision += 1
          } catch { message = "无法回收缓存图片，请重新打开媒体资料缓存重试。" }
        }
      }
      .onChange(of: query) { offset = 0 }
      .confirmationDialog(
        confirmation + "？已下载的视频和待同步操作将保留。",
        isPresented: Binding(
          get: { !confirmation.isEmpty }, set: { if !$0 { confirmation = "" } }),
        titleVisibility: .visible
      ) {
        Button(confirmation, role: .destructive) { action = confirmation }
      }
      .task(id: [query, String(offset), String(revision)]) { await load() }
      .task(id: revision) { disk = await mirror.allocatedBytes() }
      .task(id: action) { await update() }
      #if os(macOS)
        .presentationSizing(.fitted)
      #else
        .frame(minWidth: 310, minHeight: 380)
      #endif
  }

  @ViewBuilder private var feedback: some View {
    if (status?.size ?? 0) > capacity << 20 || (rejectedLimit ?? 0) >= capacity {
      MediaNotice("资料达到上限，请调高上限或清理缓存后重新同步。", .warning)
    }
    if !message.isEmpty { MediaNotice(message, .error) }
  }

  @ViewBuilder private var entries: some View {
    if rows.isEmpty { MediaInlineState("没有匹配的本机资料", icon: "magnifyingglass") }
    ForEach(rows.prefix(50), id: \.id) { clip in
      CachedEntry(client: client, clip: clip, mirror: mirror).id([clip.id, String(revision)])
    }
  }

  private var pager: some View {
    MediaPager(offset: $offset, more: rows.count > 50, pageSize: 50)
  }

  #if os(macOS)
    private var desktop: some View {
      VStack(spacing: 0) {
        HStack {
          MediaHeading("媒体资料缓存")
          Spacer()
          if let disk {
            Text("全部服务器共占用 " + ByteCountFormatter.string(fromByteCount: disk, countStyle: .file))
              .foregroundStyle(.secondary)
          }
        }.padding(20)
        Divider()
        if compact {
          MediaChoiceGroup(
            "缓存内容", selection: $showUsage, options: [(false, "缓存列表"), (true, "空间管理")]
          )
          .padding(.horizontal, 20).padding(.top, 8)
        }
        HStack(spacing: 0) {
          if !compact || showUsage {
            ScrollView {
              VStack(alignment: .leading, spacing: 18) {
                Text("当前服务器").font(.headline)
                usage("媒体资料", "film", (status?.count, status?.size), $capacity, 4096)
                usage("图片", "photo", (status?.imageCount, status?.imageBytes), $imageCapacity, 8192)
                Text("每次同步最多补充 24 张图片。降低图片上限会移除旧图，资料超限时暂停同步。")
                  .font(.callout).foregroundStyle(.secondary).fixedSize(
                    horizontal: false, vertical: true)
                feedback
              }.padding(20)
            }.frame(width: compact ? nil : 286)
          }
          if !compact { Divider() }
          if !compact || !showUsage {
            NavigationStack {
              VStack(spacing: 12) {
                MediaSearchField("搜索片名、演员、简介或路径", text: $query)
                  .padding(.horizontal, 12)
                List { entries }.listStyle(.inset).scrollContentBackground(.hidden)
                pager.padding(.horizontal, 16)
              }.padding(.vertical, 14)
            }
          }
        }
        if compact && !showUsage {
          feedback.padding(.horizontal, 16)
        }
        Divider()
        HStack(spacing: 12) {
          Button("同步", systemImage: "arrow.triangle.2.circlepath") { action = "同步" }.buttonStyle(
            MediaButtonStyle(.inline))
          Button("重建索引") { confirmation = "重建索引" }.buttonStyle(MediaButtonStyle(.inline))
          if busy { MediaLoading().controlSize(.small) }
          Spacer()
          Button("清理缓存", role: .destructive) { confirmation = "清理缓存" }.buttonStyle(
            MediaButtonStyle(.inline))
          Button("完成") { dismiss() }.buttonStyle(MediaButtonStyle(.primary)).keyboardShortcut(
            .defaultAction)
        }.disabled(busy).padding(16)
      }.mediaPanelSize(750, 540, minimum: 460)
        .onGeometryChange(for: Bool.self) {
          $0.size.width < 665
        } action: {
          compact = $0
        }
    }

    private func usage(
      _ title: String, _ icon: String, _ stats: (Int?, Int?), _ limit: Binding<Int>,
      _ maximum: Int
    ) -> some View {
      let (count, bytes) = stats
      return VStack(alignment: .leading, spacing: 10) {
        HStack {
          Label(title, systemImage: icon).font(.headline)
          Spacer()
          if let count { Text("\(count) 项").foregroundStyle(.secondary) }
        }
        let used = Double(bytes ?? 0) / 1_048_576
        MediaProgress(used / Double(max(1, limit.wrappedValue)), label: "缓存占用")
        Text("已用 " + ByteCountFormatter.string(fromByteCount: Int64(bytes ?? 0), countStyle: .file))
          .font(.callout).foregroundStyle(.secondary)
        cacheLimit("上限", limit, maximum)
      }.mediaCard()
    }
  #endif

  private func cacheLimit(_ title: String, _ limit: Binding<Int>, _ maximum: Int) -> some View {
    MediaAmount(
      title, limit, 64...maximum, "MiB", [64, 256, 512, 1024, 2048, 4096, 8192], step: 64)
  }

  private func load() async {
    do {
      let result = try await mirror.page(client.address, query: query, offset: offset)
      try Task.checkCancellation()
      if result.isEmpty && offset > 0 {
        offset -= 50
        return
      }
      rows = result
      status = try await mirror.status(client.address)
    } catch { if !Task.isCancelled { message = "无法读取本机资料" } }
  }

  private func update() async {
    guard !action.isEmpty else { return }
    busy = true
    defer {
      busy = false
      action = ""
      revision += 1
    }
    message = ""
    rejectedLimit = nil
    let limit = capacity
    do {
      UserDefaults.standard.set(action == "清理缓存", forKey: "MyMedia.pauseMirror." + client.address)
      if action != "同步" { offset = 0 }
      if action == "清理缓存" {
        ShelfStore.shared(client).clearHomeCards()
        try await mirror.clear(client.address)
        #if os(iOS)
          await mirror.updateSpotlight(client.address, enabled: false)
        #endif
      } else {
        try await mirror.sync(client.address, limit: limit << 20, rebuild: action == "重建索引")
        #if os(iOS)
          await mirror.updateSpotlight(
            client.address,
            enabled: UserDefaults.standard.object(forKey: "indexSpotlight") as? Bool ?? true)
        #endif
      }
    } catch URLError.dataLengthExceedsMaximum {
      rejectedLimit = limit
    } catch {
      message = "同步中断，已保留最后成功的批次。"
    }
  }
}

struct CachedEntry: View {
  let client: PlaybackClient
  let clip: Clip
  var mirror: LibraryMirror? = LibraryMirror.shared
  private var downloaded: Bool {
    guard let store = DownloadStore.shared,
      let copy = try? store.lookup(client.address, item: clip.id)
    else { return false }
    return store.localFile(copy) != nil
  }
  @ViewBuilder var detail: some View {
    let available = downloaded
    List {
      CachedImage(
        mirror: mirror, server: client.address, path: clip.detail("backdrop"), width: 480)
      Text(clip.display).font(.title2)
      if !clip.summary.isEmpty { Text(clip.summary) }
      if available {
        PlaybackLink {
          PlayerScreen(
            client: client, clip: clip, episodes: [clip], mode: "auto", paged: clip.supportsEpisodes
          )
        } label: {
          Text("播放本机副本")
        }
      } else {
        MediaNotice("仅缓存资料，未下载视频")
      }
      OfflineMarkButton(client: client, clip: clip)
      ClipInfo(item: clip)
      ShelfActions(client: client, item: clip, episodes: [clip])
    }.mediaDestination().navigationTitle(clip.libraryName)
  }

  var posterCard: some View {
    NavigationLink {
      detail
    } label: {
      VStack(alignment: .leading, spacing: 7) {
        Rectangle().fill(.primary.opacity(0.08)).aspectRatio(PosterLayout.aspect, contentMode: .fit)
          .overlay {
            Image(systemName: "film").foregroundStyle(.secondary)
            CachedImage(mirror: mirror, server: client.address, path: clip.thumbnail, width: 110)
          }.clipShape(.rect(cornerRadius: 12))
        Text(clip.title).font(.subheadline.weight(.semibold)).lineLimit(1)
        Text(
          [clip.episode.isEmpty ? "" : "第 " + clip.episode + " 集", downloaded ? "已下载" : "仅资料"]
            .filter { !$0.isEmpty }.joined(separator: " · ")
        )
        .font(.footnote).foregroundStyle(.secondary).lineLimit(1)
      }.frame(width: 110, alignment: .leading)
    }.buttonStyle(MediaCardButtonStyle())
  }

  var body: some View {
    let available = downloaded
    NavigationLink {
      detail
    } label: {
      HStack {
        CachedImage(mirror: mirror, server: client.address, path: clip.thumbnail, width: 58)
        VStack(alignment: .leading) {
          Text(clip.display)
          Text(clip.libraryName + (available ? " · 已下载，可离线播放" : " · 仅资料")).font(.caption)
        }
      }
    }
  }
}

private struct CachedImage: View {
  let mirror: LibraryMirror?
  let server: String
  let path: String
  let width: CGFloat
  @State private var image: CGImage?
  var body: some View {
    ZStack {
      if let image {
        Image(decorative: image, scale: 1).resizable().scaledToFit().frame(
          maxWidth: width, maxHeight: width * 1.5)
      } else {
        Color.clear.frame(width: 0, height: 0)
      }
    }.task(id: [server, path]) {
      image = nil
      guard !path.isEmpty, let data = try? await mirror?.image(server, path: path),
        !Task.isCancelled
      else { return }
      image = MirrorImage.decode(data)
    }
  }
}
