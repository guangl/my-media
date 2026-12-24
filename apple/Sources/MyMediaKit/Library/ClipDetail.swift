import MyMediaUI
import SwiftUI

struct ClipDetail: View {
  @Environment(\.scenePhase) private var scenePhase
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
  @State var episodes: [Clip] = []
  @State var window = EpisodeWindow()
  @State private var pendingPage = ""
  @State var episodeRevision = 0
  @State private var indexReceived: ContinuousClock.Instant?
  @State private var resolvingEpisode: Bool
  @State var resume = WatchReply()
  @State var message = ""
  @State private var metadata: [String: Clip] = [:]
  var item: Clip {
    let selected = playback.selected ?? clip
    return metadata[selected.id] ?? (selected.id == clip.id ? clip : selected)
  }
  private var canResume: Bool {
    resumeID == item.id && (resume.records.first.map { !$0.watched && $0.position > 0 } ?? false)
  }
  private var store: ShelfStore { ShelfStore.shared(client) }
  @State private var order = false
  @State private var showTitle = false
  @State private var heroHeight: CGFloat = 480

  private var sectionSpacing: CGFloat {
    #if os(macOS)
      32
    #else
      14
    #endif
  }
  @State private var deletion = DeletionFlow()
  @State private var deletionTarget: Clip?
  @State var resumeID = ""

  init(
    client: PlaybackClient, library: String, clip: Clip, exactEpisode: Bool = false,
    episodes: [Clip] = []
  ) {
    self.client = client
    self.library = library
    self.clip = DetailFields.shared.read(clip, server: client.address) ?? clip
    self.exactEpisode = exactEpisode
    _resolvingEpisode = State(initialValue: !exactEpisode && clip.supportsEpisodes)
    _episodes = State(
      initialValue: episodes.isEmpty
        ? RecentEpisodes.shared.read(client, library: library, clip: clip) : episodes)
  }

  @State var marking = false

  #if os(macOS)
    private var watchButton: some View {
      let subject = item.series.isEmpty ? "影片" : "本集"
      let title = "将" + subject + (watched ? "标记为未观看" : "标记为已观看")
      return Button {
        mark("item", !watched)
      } label: {
        CinemaCircle(title: title, icon: watched ? "eye.fill" : "eye")
          .foregroundStyle(watched ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
      }.buttonStyle(.plain).disabled(marking).accessibilityValue(item.episodeLabel)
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
      if !item.series.isEmpty && episodes.count > 1 {
        Menu("批量标记观看状态", systemImage: "eye") { watchActions }.disabled(marking)
      }
      Button("观看顺序") { order = true }
      Divider()
      Button("删除源文件…", systemImage: "trash", role: .destructive) {
        deletionTarget = item
        deletion.begin(item)
      }
    } label: {
      Label("更多", systemImage: "ellipsis").labelStyle(.iconOnly).foregroundStyle(.primary)
    }
    .menuIndicator(.hidden).tint(.primary).help("更多").disabled(resolvingEpisode)
  }

  private var showsEpisodes: Bool {
    !item.series.isEmpty && !episodes.isEmpty
      && (episodes.count > 1 || !item.episode.isEmpty || !item.season.isEmpty)
  }

  private var episodeList: some View {
    EpisodePicker(
      client: client, episodes: episodes, current: item,
      resume: playback.lastPlayed, window: window,
      request: { anchor in
        guard !marking, !resolvingEpisode, !anchor.isEmpty else { return }
        if anchor.hasPrefix("start:"), !pendingPage.isEmpty { return }
        pendingPage = anchor == item.id ? "" : anchor
      }, controls: { EmptyView() })
  }

  private var hasCast: Bool {
    (item.provider == "bangumi" && !item.externalID.isEmpty)
      || Favorite.roles.contains { $0 != "characters" && !Favorite.names(item, $0).isEmpty }
  }

  private var cast: some View { CastStrip(store: store, item: item) }

  @ViewBuilder private var versions: some View {
    if !resolvingEpisode {
      VersionSelector(
        client: client, library: library, clip: item, selected: $playback.selected,
        onManual: { manualVersion = $0.id })
    }
  }

  #if os(macOS)
    private var desktopSections: some View {
      VStack(alignment: .leading, spacing: 24) {
        if showsEpisodes {
          VStack(alignment: .leading, spacing: 8) {
            EpisodeSummary(client: client, clip: item)
            episodeList
          }
        }
        if hasCast {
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
          artworkHeight: heroHeight, play: { playback.begin(restart: $0) },
          controls: {
            #if os(macOS)
              watchButton
            #else
              EmptyView()
            #endif
          }
        ).disabled(resolvingEpisode)
        VStack(alignment: .leading, spacing: 14) {
          if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
          if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
          if let reason = item.episodeBlock { Text(reason).foregroundStyle(.secondary) }
          #if os(macOS)
            desktopSections
          #else
            phoneActions.disabled(resolvingEpisode)
            DetailSynopsis(text: item.summary).font(.subheadline).id(item.id)
            if !item.summary.isEmpty {
              IntelligencePanel(title: item.display, synopsis: item.summary).id(item.id)
            }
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
            if showsEpisodes { episodeList }
            if hasCast {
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
    .task(id: clip.id, priority: .utility) {
      guard let url = clip.detailImage(clip.detail("still"), client: client) else { return }
      await prefetchArtwork([url], pixels: 640)
    }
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
      .mediaPage()
      .navigationTitle(item.series.isEmpty ? item.title : item.series)
      .toolbar { ToolbarItem(placement: .primaryAction) { moreActions } }
    #endif
    .navigationDestination(isPresented: $order) { WatchOrder(client: client, clip: item) }
    .sheet(
      isPresented: $deletion.shown, onDismiss: { deletionTarget = nil },
      content: {
        if let target = deletionTarget {
          SourceDeletion(
            client: client, clip: target, episodes: episodes, finished: { sourceDeleted = true },
            model: deletion
          )
        }
      }
    )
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
      } else if let data = try? await ArtworkBytes.shared.load(url), !Task.isCancelled {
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
    .modifier(
      DetailPlaybackDestination(
        state: $playback, client: client, item: item, episodes: episodes,
        exactVersion: manualVersion == item.id)
    )
    .task(id: resolvingEpisode ? nil : item.id) {
      guard !resolvingEpisode else { return }
      if resumeID != item.id { resume = WatchReply() }
      await refresh()
    }
    .task(id: scenePhase == .active && !resolvingEpisode && !playback.showing ? item.id : nil) {
      guard scenePhase == .active, !resolvingEpisode, !playback.showing else { return }
      // The shelf snapshot can predate a background translation. Keep it
      // visible until the full record for this exact episode arrives.
      let id = item.id
      let indexed = episodes.first { $0.id == id }
      if let cached = DetailFields.shared.read(indexed ?? item, server: client.address) {
        acceptMetadata(cached)
        // A fresh server index already confirmed this exact revision.
        if indexed != nil, let indexReceived, indexReceived.duration(to: .now) < .seconds(15) {
          return
        }
      }
      guard let latest = try? await client.clips([id]).first, !Task.isCancelled,
        item.id == id
      else { return }
      DetailFields.shared.save(latest, server: client.address)
      acceptMetadata(latest)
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
    .task(id: pendingPage) { await loadPage(pendingPage) }
  }

  private func acceptMetadata(_ detail: Clip) {
    let previous = metadata[detail.id] ?? (detail.id == clip.id ? clip : nil)
    guard DetailPlayback.accepts(detail, replacing: previous) else { return }
    if let row = episodes.first(where: { $0.id == detail.id }),
      !DetailPlayback.accepts(detail, replacing: row)
    {
      return
    }
    if metadata[detail.id] != detail { metadata[detail.id] = detail }
    if let index = episodes.firstIndex(where: { $0.id == detail.id }) {
      let progress = episodes[index].progress
      episodes[index] = detail
      episodes[index].progress = progress
    }
  }

  private func loadEpisodes() async {
    defer { if !Task.isCancelled { resolvingEpisode = false } }
    do {
      pendingPage = ""
      let origin = item.id
      let anchor = playback.selected?.id ?? (exactEpisode ? clip.id : "recent")
      let result = try await EpisodeWindow.fetch(
        client, library: library, clip: clip, anchor: anchor, fillSeason: true)
      try Task.checkCancellation()
      guard item.id == origin, !playback.showing else { return }
      var rows = result.items
      if resumeID == origin, let index = rows.firstIndex(where: { $0.id == origin }) {
        rows[index].progress = resume.records.first ?? .init()
      }
      var next = playback
      next.refresh(
        rows, recent: rows.first { $0.id == result.episodeRecent },
        preserveSelection: exactEpisode || !manualVersion.isEmpty)
      let selected = next.selected ?? clip
      let row = rows.first { $0.id == selected.id }
      let detail: Clip?
      if let row, row.id != origin || resolvingEpisode {
        detail = try? await fullDetail(row)
      } else {
        detail = nil
      }
      guard !Task.isCancelled, item.id == origin, !playback.showing, pendingPage.isEmpty,
        playback.launchID == next.launchID else { return }
      window.replace(result)
      RecentEpisodes.shared.remember(rows, client: client, library: library, clip: clip)
      episodes = rows
      indexReceived = .now
      if let detail { acceptMetadata(detail) }
      if let row, row.id != resumeID { seedProgress(detail ?? row) }
      playback = next
    } catch { if !Task.isCancelled { message = "选集加载失败" } }
  }

  private func fullDetail(_ row: Clip) async throws -> Clip {
    try await DetailFields.shared.selection(row, server: client.address) {
      try await client.clips([row.id]).first
    }
  }

  private func seedProgress(_ target: Clip) {
    resumeID = target.id
    resume = .with { $0.records = [target.progress] }
  }

  private func loadPage(_ anchor: String) async {
    guard !anchor.isEmpty else { return }
    defer { if pendingPage == anchor { pendingPage = "" } }
    do {
      let origin = item.id
      let local = episodes.first { $0.id == anchor && $0.season == item.season }
      let page: EpisodeWindow.Page?
      if local != nil {
        page = nil
      } else {
        page = try await EpisodeWindow.fetch(
          client, library: library, clip: clip, anchor: anchor, fillSeason: true)
      }
      guard !Task.isCancelled, pendingPage == anchor, !marking else { return }
      if let page, anchor.hasPrefix("start:") {
        window.extend(page, at: anchor, rows: &episodes)
        return
      }
      // Index rows omit artwork, synopsis and scores. Keep the old hero until detail arrives.
      guard let row = local ?? page?.items.first(where: { $0.id == anchor }) else {
        throw URLError(.badServerResponse)
      }
      let target = try await fullDetail(row)
      guard !Task.isCancelled, pendingPage == anchor, item.id == origin,
        !playback.showing, !marking else { return }
      if let page {
        episodes = page.items
        window.replace(page)
        indexReceived = .now
      }
      acceptMetadata(target)
      seedProgress(target)
      playback.selected = target
    } catch {
      if !Task.isCancelled { message = "选集加载失败，请重新滑动或切换季" }
    }
  }
}
