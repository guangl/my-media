import SwiftUI

struct DetailSynopsis: View {
  let text: String
  var previewLines = 3
  @State private var expanded = false
  @State private var fullHeight: CGFloat = 0
  @State private var previewHeight: CGFloat = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  static func needsExpansion(full: CGFloat, preview: CGFloat) -> Bool {
    preview > 0 && full > preview + 0.5
  }

  private var moreLabel: some View {
    Text("显示全部").font(.subheadline.weight(.semibold)).fixedSize()
  }

  private var preview: some View {
    Text(text).lineSpacing(5).lineLimit(previewLines).fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: .infinity, alignment: .leading)
      .onGeometryChange(for: CGFloat.self) {
        $0.size.height
      } action: {
        previewHeight = $0
      }
      .background {
        Text(text).lineSpacing(5).lineLimit(nil).fixedSize(horizontal: false, vertical: true)
          .onGeometryChange(for: CGFloat.self) {
            $0.size.height
          } action: {
            fullHeight = $0
          }
          .hidden()
      }
  }

  var body: some View {
    if !text.isEmpty {
      if expanded {
        VStack(alignment: .trailing, spacing: 0) {
          Text(text).lineSpacing(5).lineLimit(nil).fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
          Button("收起") { toggle() }.font(.subheadline.weight(.semibold))
            .frame(minHeight: 36).buttonStyle(.borderless)
        }
      } else {
        let truncated = Self.needsExpansion(full: fullHeight, preview: previewHeight)
        preview
          #if os(macOS)
            .mask {
              VStack(spacing: 0) {
                Color.white
                if truncated {
                  HStack(spacing: 0) {
                    Color.white
                    LinearGradient(
                      colors: [.white, .clear], startPoint: .leading, endPoint: .trailing
                    )
                    .frame(width: 24)
                    moreLabel.padding(.leading, 4).padding(.top, 3).hidden()
                  }.fixedSize(horizontal: false, vertical: true)
                }
              }
            }
          #else
            .overlay(alignment: .bottomTrailing) {
              if truncated {
                // Fade only the end of the last line, including over a custom wallpaper.
                moreLabel.padding(.leading, 28).padding(.top, 3)
                .hidden().background {
                  HStack(spacing: 0) {
                    LinearGradient(
                      colors: [.clear, .black], startPoint: .leading, endPoint: .trailing
                    )
                    .frame(width: 24)
                    Color.black
                  }
                }.blendMode(.destinationOut).accessibilityHidden(true)
              }
            }
            .compositingGroup()
          #endif
          .overlay(alignment: .bottomTrailing) {
            if truncated {
              Button {
                toggle()
              } label: {
                moreLabel.foregroundStyle(.tint).padding(.top, 20).contentShape(Rectangle())
              }.buttonStyle(.plain)
            }
          }
      }
    }
  }

  private func toggle() {
    withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) { expanded.toggle() }
  }
}

// Keep dismissal out of the view that registers the player destination.
// On macOS a push can invalidate dismiss repeatedly while rebuilding that destination.
private struct DetailDismissal: View {
  @Environment(\.dismiss) private var dismiss
  let sourceDeleted: Bool

  var body: some View {
    Color.clear.onChange(of: sourceDeleted) { _, deleted in
      if deleted { dismiss() }
    }
  }
}

struct ClipDetail: View {
  @State private var sourceDeleted = false
  @Environment(\.cinemaStyle) private var style
  @State private var posterAccent: Color?
  @Environment(\.colorScheme) private var scheme
  let client: PlaybackClient
  let library: String
  let clip: Clip
  let exactEpisode: Bool
  @State private var manualVersion = ""
  @State private var playback = DetailPlayback()
  @State private var episodes: [Clip] = []
  @State private var episodeRevision = 0
  @State private var resolvingEpisode: Bool
  @State private var resume = WatchReply()
  @State private var message = ""
  private var item: Clip { playback.selected ?? clip }
  private var canResume: Bool {
    resumeID == item.id && (resume.records.first.map { !$0.watched && $0.position > 0 } ?? false)
  }
  private var store: ShelfStore { ShelfStore.shared(client) }
  @State private var order = false
  @State private var showTitle = false
  @State private var heroHeight: CGFloat = 480

  nonisolated static func artworkHeight(for viewportHeight: CGFloat) -> CGFloat {
    min(560, max(480, (viewportHeight * 0.64).rounded()))
  }

  private var sectionSpacing: CGFloat {
    #if os(macOS)
      32
    #else
      14
    #endif
  }
  @State private var deletion = DeletionFlow()
  @State private var deletionTarget: Clip?
  @State private var resumeID = ""

  init(
    client: PlaybackClient, library: String, clip: Clip, exactEpisode: Bool = false,
    episodes: [Clip] = []
  ) {
    self.client = client
    self.library = library
    self.clip = clip
    self.exactEpisode = exactEpisode
    _resolvingEpisode = State(initialValue: !exactEpisode && !clip.series.isEmpty)
    _episodes = State(initialValue: episodes)
  }

  @State private var marking = false

  private var watched: Bool {
    if resumeID == item.id { return resume.records.first?.watched ?? false }
    return episodes.first(where: { $0.id == item.id })?.progress.watched ?? item.progress.watched
  }

  @ViewBuilder private var watchActions: some View {
    let states = EpisodeWatchStates(episodes, current: item, watched: watched)
    Button(watched ? "将本集标记为未观看" : "将本集标记为已观看") { mark("item", !watched) }
    if states.season.contains(false) {
      Button("将本季标记为已观看") { mark("season", true) }
    }
    if states.season.contains(true) {
      Button("将本季标记为未观看") { mark("season", false) }
    }
    if states.series.contains(false) {
      Button("将所有季标记为已观看") { mark("series", true) }
    }
    if states.series.contains(true) {
      Button("将所有季标记为未观看") { mark("series", false) }
    }
  }

  #if os(macOS)
    private var watchMenu: some View {
      Menu {
        watchActions
      } label: {
        Label("标记观看状态", systemImage: watched ? "eye.fill" : "eye")
      }.menuIndicator(.hidden).disabled(marking)
        .menuStyle(.borderlessButton).labelStyle(.iconOnly).fixedSize()
        .tint(.primary).frame(width: 44, height: 44)
        .background(.thinMaterial, in: Circle()).overlay(Circle().stroke(.white.opacity(0.18)))
        .help("标记观看状态")
    }
  #endif

  #if os(iOS)
    private var phoneActions: some View {
      HStack(spacing: 8) {
        Button(watched ? "标为未看" : "标为已看", systemImage: watched ? "eye.slash" : "eye") {
          mark("item", !watched)
        }.disabled(marking).accessibilityValue(item.episodeLabel)
        DownloadButton(client: client, clip: item, episodes: episodes)
        ShelfActions(client: client, item: item, episodes: episodes, compact: true, detailBar: true)
      }.labelStyle(.iconOnly).buttonStyle(.glass).tint(.primary)
        .font(.title3).frame(maxWidth: .infinity)
    }
  #endif

  private var moreActions: some View {
    Menu {
      Button("从头播放", systemImage: "arrow.counterclockwise") {
        playback.begin(restart: true)
      }.disabled(!item.playable || resolvingEpisode)
      if !item.series.isEmpty {
        Menu("标记为…", systemImage: "eye") { watchActions }.disabled(marking)
      }
      if let url = item.providerLink { Link("查看来源资料", destination: url) }
      Button("观看顺序") { order = true }
      Divider()
      Button("删除源文件…", systemImage: "trash", role: .destructive) {
        deletionTarget = item
        deletion.begin(item)
      }
    } label: {
      Label("更多", systemImage: "ellipsis").labelStyle(.iconOnly).foregroundStyle(.primary)
    }
    .menuIndicator(.hidden).tint(.primary).help("更多")
  }

  private var episodeList: some View {
    EpisodePicker(
      client: client, episodes: episodes, current: item, selected: $playback.selected,
      resume: playback.lastPlayed
    ) { EmptyView() }
  }

  @ViewBuilder private var cast: some View {
    if Favorite.people(item).isEmpty && !(item.provider == "bangumi" && !item.externalID.isEmpty) {
      Text("暂无演职员资料").foregroundStyle(.secondary)
    } else {
      CastStrip(store: store, item: item)
    }
  }

  private var versions: some View {
    VersionSelector(
      client: client, library: library, clip: item, selected: $playback.selected,
      onManual: { manualVersion = $0.id })
  }

  #if os(macOS)
    private var desktopSections: some View {
      VStack(alignment: .leading, spacing: 24) {
        if !item.series.isEmpty && !episodes.isEmpty { episodeList }
        if !Favorite.people(item).isEmpty
          || (item.provider == "bangumi" && !item.externalID.isEmpty)
        {
          VStack(alignment: .leading, spacing: 10) {
            Text("演职员").font(.headline)
            cast
          }
        }
        WorkExtras(client: client, library: library, item: item)
        versions
      }
    }
  #endif
}

extension ClipDetail {
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: sectionSpacing) {
        DetailHero(
          client: client, item: item, episodes: episodes,
          position: canResume ? resume.records.first?.position : nil,
          artworkHeight: heroHeight, play: { playback.begin(restart: $0) }
        ) {
          #if os(macOS)
            watchMenu
          #else
            EmptyView()
          #endif
        }
        VStack(alignment: .leading, spacing: 14) {
          if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
          if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
          if let reason = item.episodeBlock { Text(reason).foregroundStyle(.secondary) }
          #if os(macOS)
            desktopSections
          #else
            phoneActions
            DetailSynopsis(text: item.summary).font(.subheadline).id(item.id)
            if !item.detailScores.isEmpty {
              ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 20) {
                  ForEach(item.detailScores, id: \.source) { score in
                    HStack(spacing: 6) {
                      if score.source == "LOCAL" || score.source == "评分" {
                        Image(systemName: "star.fill").foregroundStyle(.yellow)
                          .accessibilityLabel("评分")
                      } else {
                        Text(score.source).font(.caption.bold()).padding(4)
                          .foregroundStyle(.black).background(.yellow, in: .rect(cornerRadius: 4))
                      }
                      Text(score.value).font(.headline.monospacedDigit())
                    }
                  }
                }
              }.defaultScrollAnchor(.center, for: .alignment).scrollBounceBehavior(.basedOnSize)
            }
            if !episodes.isEmpty && !item.series.isEmpty { episodeList }
            if !Favorite.people(item).isEmpty
              || (item.provider == "bangumi" && !item.externalID.isEmpty)
            {
              Text("演职员").font(.headline)
              cast
            }
            if !item.detail("summary").isEmpty && item.summary != item.detail("summary") {
              Text("剧情简介").font(.headline)
              DetailSynopsis(text: item.detail("summary")).font(.subheadline)
            }
            if !item.productionNotes.isEmpty {
              Text(item.productionNotes.joined(separator: "\n"))
                .font(.subheadline).lineSpacing(4).foregroundStyle(.secondary)
            }
            WorkExtras(client: client, library: library, item: item)
            VStack(alignment: .leading, spacing: 6) {
              if !item.path.isEmpty {
                Text(URL(fileURLWithPath: item.path).lastPathComponent).textSelection(.enabled)
              }
              if !item.technical.isEmpty { Text(item.technical) }
              versions
            }.font(.footnote).foregroundStyle(.secondary)
          #endif
        }.padding(.horizontal, Cinema.inset).padding(.bottom, 32)
      }
    }
    .disabled(resolvingEpisode)
    #if os(iOS)
      .onScrollGeometryChange(for: Bool.self) { geometry in
        geometry.contentOffset.y + geometry.contentInsets.top > 200
      } action: { _, scrolled in
        showTitle = scrolled
      }
      .navigationTitle(showTitle ? (item.series.isEmpty ? item.title : item.series) : "")
      .ignoresSafeArea(.container, edges: .top)
    #else
      .onGeometryChange(for: CGFloat.self) {
        Self.artworkHeight(for: $0.size.height)
      } action: {
        heroHeight = $0
      }
      .navigationTitle(item.series.isEmpty ? item.title : item.series)
      .toolbar { ToolbarItem(placement: .primaryAction) { moreActions } }
    #endif
    .navigationDestination(isPresented: $order) { WatchOrder(client: client, clip: item) }
    .sheet(isPresented: $deletion.shown, onDismiss: { deletionTarget = nil }) {
      if let target = deletionTarget {
        SourceDeletion(
          client: client, clip: target, episodes: episodes, finished: { sourceDeleted = true },
          model: deletion
        ).panel
      }
    }
    .background { Wallpaper() }
    .tint(posterAccent ?? style.accent ?? Cinema.tint(scheme))
    .task(id: style.posterTint ? item.thumbnail : "") {
      posterAccent = nil
      guard style.posterTint, item.thumbnail.hasPrefix("/images/"),
        let url = URL(string: client.address)?.appending(path: item.artwork(width: 240))
      else { return }
      let cached = try? await LibraryMirror.shared?.image(client.address, path: item.thumbnail)
      if let cached {
        posterAccent = AppearanceSettings.posterColor(cached)
      } else if let (data, _) = try? await URLSession.shared.data(from: url), !Task.isCancelled {
        posterAccent = AppearanceSettings.posterColor(data)
      }
    }
    #if os(iOS)
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) { moreActions }
      }
      .toolbar(.hidden, for: .tabBar)
    #endif
    .background { DetailDismissal(sourceDeleted: sourceDeleted) }
    .navigationDestination(isPresented: $playback.showing) {
      PlayerScreen(
        client: client, clip: item, episodes: episodes, mode: "auto", fromStart: playback.fromStart,
        exactVersion: manualVersion == item.id,
        onPlaying: { played in
          playback.didPlay(played)
        })
    }
    .task(id: item.id) {
      resume = WatchReply()
      await refresh()
    }
    .onChange(of: playback.showing) { _, visible in
      if !visible {
        Task {
          await refresh()
          episodeRevision += 1
        }
      }
    }
    .task(id: episodeRevision) { await loadEpisodes() }
  }

  private func loadEpisodes() async {
    defer { if !Task.isCancelled { resolvingEpisode = false } }
    do {
      let result = try await EpisodeSection.load(client: client, library: library, clip: clip)
      episodes = result.rows
      if resumeID == item.id, let index = episodes.firstIndex(where: { $0.id == item.id }) {
        episodes[index].progress = resume.records.first ?? .init()
      }
      playback.refresh(
        episodes, recent: result.last, preserveSelection: exactEpisode || !manualVersion.isEmpty)
    } catch { if !Task.isCancelled { message = "选集加载失败" } }
  }

  func refresh() async {
    do {
      let anchor = item.id
      await ProgressJournal.shared.flush(client)
      let result = try await client.records("resume", item: anchor)
      if !Task.isCancelled, item.id == anchor {
        resumeID = anchor
        resume = result
        if let index = episodes.firstIndex(where: { $0.id == anchor }) {
          episodes[index].progress = result.records.first ?? .init()
        }
      }
    } catch { message = "未能读取续播进度" }
  }
  func mark(_ scope: String, _ watched: Bool) {
    guard !marking else { return }
    let target = item
    marking = true
    Task {
      defer { marking = false }
      do {
        try await DetailPlayback.mark(target, scope: scope, watched: watched) {
          try await client.watch($0)
        }
        message = ""
        if scope == "item", target.id == item.id {
          var updated = target
          updated.progress.watched = watched
          updated.progress.position = 0
          playback.selected = updated
          resumeID = ""
          if let index = episodes.firstIndex(where: { $0.id == target.id }) {
            episodes[index].progress = updated.progress
          }
        }
        episodeRevision += 1
        await refresh()
      } catch { message = "未能更新观看状态" }
    }
  }
}

struct EpisodeWatchStates {
  private(set) var season: Set<Bool> = []
  private(set) var series: Set<Bool> = []

  init(_ episodes: [Clip], current: Clip, watched: Bool) {
    guard !current.series.isEmpty else { return }
    for episode in episodes {
      let state = episode.id == current.id ? watched : episode.progress.watched
      series.insert(state)
      if episode.season == current.season { season.insert(state) }
    }
    if !episodes.contains(where: { $0.season != current.season }) { series.removeAll() }
  }
}

struct DetailPlayback {
  var selected: Clip?
  var showing = false
  private(set) var lastPlayed: Clip?
  private(set) var fromStart = false
  private var followingPlayback = false
  private var opened = false

  mutating func begin(restart: Bool) {
    fromStart = restart
    showing = true
  }

  mutating func didPlay(_ played: Clip) {
    selected = played
    lastPlayed = played
    followingPlayback = true
  }

  mutating func refresh(_ episodes: [Clip], recent: Clip?, preserveSelection: Bool) {
    guard !showing else { return }
    if followingPlayback, let played = lastPlayed {
      followingPlayback = false
      let updated = episodes.first { $0.id == played.id } ?? played
      lastPlayed = updated
      selected = EpisodeSection.destination(after: updated, in: episodes)
    } else if !opened {
      lastPlayed = recent
      if !preserveSelection, selected == nil {
        if let recent {
          selected = EpisodeSection.destination(after: recent, in: episodes)
        } else {
          // The catalog poster represents a work, not a specific episode.
          // EpisodeSection.load returns numeric season and episode order.
          selected =
            episodes.first {
              $0.playable && ($0.season.isEmpty || (Int($0.season) ?? 0) > 0)
                && (Int($0.episode) ?? 0) > 0
            } ?? episodes.first(where: \.playable)
        }
      }
    }
    opened = true
  }

  @MainActor static func mark(
    _ item: Clip, scope: String, watched: Bool,
    send: (WatchRequest) async throws -> WatchReply
  ) async throws {
    var req = WatchRequest()
    req.action = "mark"
    req.itemID = item.id
    req.scope = scope
    req.watched = watched
    _ = try await send(req)
  }
}
