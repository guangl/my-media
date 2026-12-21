import MyMediaUI
import SwiftUI

extension Clip {
  var cinemaMetadata: String {
    [String(detail("date").prefix(4)), detailTags].filter { !$0.isEmpty }.joined(separator: "  ·  ")
  }
}

struct PlayPill: View {
  @Environment(\.colorScheme) private var scheme
  let title: String
  var body: some View {
    Label(title, systemImage: "play.fill").font(.headline)
      .padding(.horizontal, 24).frame(minWidth: 118, minHeight: 44)
      .foregroundStyle(scheme == .light ? .white : .black)
      .background(scheme == .light ? Color.black : Color.white, in: Capsule())
  }
}

struct CinemaCircle: View {
  let title: String
  let icon: String
  @State private var hovered = false
  @Environment(\.accessibilityReduceMotion) private var reduced
  var body: some View {
    Label(title, systemImage: icon).labelStyle(.iconOnly).font(.title3.weight(.medium))
      .frame(width: 44, height: 44).background(.thinMaterial, in: Circle())
      .overlay(Circle().strokeBorder(.primary.opacity(hovered ? 0.32 : 0.08)))
      .contentShape(Circle()).onHover { hovered = $0 }
      .scaleEffect(hovered && !reduced ? 1.05 : 1)
      .animation(reduced ? nil : .easeOut(duration: 0.14), value: hovered).help(title)
  }
}

extension Clip {
  var shelfTime: String {
    guard !progress.watched, progress.position.isFinite, progress.position > 0 else { return "" }
    let time = clockText(progress.position)
    if time.hasPrefix("0:") { return String(time.dropFirst(2)) }
    return time.count == 7 ? "0" + time : time
  }

  var shelfUnavailable: String {
    if !reason.isEmpty { return reason }
    return state == "offline" ? "媒体离线" : "暂不可播"
  }

  var shelfPlayTitle: String {
    guard playable else { return shelfUnavailable }
    let episodeText = episode.isEmpty ? "" : "第 " + episode + " 集"
    let action = shelfTime.isEmpty ? "播放" : "继续播放"
    let title = [action, episodeText].filter { !$0.isEmpty }.joined(separator: " ")
    return shelfTime.isEmpty ? title : title + " · " + shelfTime
  }

  var shelfQuality: String {
    let video = technical.uppercased()
    var tags = [String]()
    let compact = video.replacingOccurrences(of: " ", with: "").replacingOccurrences(
      of: "×", with: "X")
    if compact.contains("3840X") || compact.contains("4096X") || video.contains("4K") {
      tags.append("4K")
    } else if compact.contains("1920X") || video.contains("1080P") {
      tags.append("HD")
    }
    if video.contains("DOLBY VISION") {
      tags.append("DV")
    } else if video.contains("HDR") || video.contains("HLG") || video.contains("PQ") {
      tags.append("HDR")
    }
    return tags.joined(separator: " ")
  }
}

struct FeatureBanner: View {
  @Environment(\.colorScheme) private var scheme
  private var ink: Color {
    scheme == .light ? .black : .white
  }
  @Environment(\.cinemaStyle) private var style
  let store: ShelfStore
  let items: [Clip]
  var leadingBanner = false
  #if os(iOS)
    @Environment(\.verticalSizeClass) private var verticalSize
  #endif
  @State private var page: Int? = 0
  @State private var adding = false
  @State private var unavailable = Set<URL>()
  @State private var stopped = false
  @Environment(\.accessibilityReduceMotion) private var reduced
  @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
  @Environment(\.scenePhase) private var phase
  private var rotating: Bool {
    style.motion && items.count > 1 && !reduced && !voiceOver && !stopped && !adding
      && phase == .active
  }
  var body: some View {
    if !items.isEmpty {
      let current = HomeArtwork.index(page ?? 0, count: items.count)
      let item = items[current]
      carousel(item)
        .foregroundStyle(ink)
        .buttonStyle(.plain)
        .overlay(alignment: .bottomTrailing) {
          #if os(macOS)
            controls(current).padding(.trailing, Cinema.inset + 16).padding(.bottom, 14)
          #else
            controls(current)
          #endif
        }
        .contextMenu {
          Button("加入片单", systemImage: "plus") { adding = true }
          if style.motion && items.count > 1 && !reduced && !voiceOver {
            Button(stopped ? "开始轮播" : "暂停轮播") { stopped.toggle() }
          }
        }
        .sheet(isPresented: $adding) { PlaylistDestination(store: store, items: [item.id]) }
        .task(id: item.id, priority: .utility) {
          await RecentEpisodes.shared.prepareFeatured(item, client: store.client)
        }
        .task(id: rotating ? items.count : 0) {
          guard rotating else { return }
          while !Task.isCancelled {
            do { try await Task.sleep(for: .seconds(8)) } catch { return }
            move(to: HomeArtwork.index(page ?? 0, count: items.count) + 1)
          }
        }
    }
  }

  private func move(to target: Int) {
    #if os(iOS)
      let target = verticalSize == .compact ? HomeArtwork.index(target, count: items.count) : target
    #endif
    let animated = style.motion && !reduced
    if animated {
      withAnimation(.smooth(duration: 0.42)) { page = target }
      return
    }
    page = HomeArtwork.index(target, count: items.count)
  }

  @ViewBuilder private func carousel(_ item: Clip) -> some View {
    #if os(macOS)
      spotlight(item).id(item.id).transition(.opacity)
        .homeBannerFrame(expanded: leadingBanner)
    #else
      if items.count > 1 && verticalSize == .compact {
        // Landscape safe-area margins can shift a paged scroll view after rotation.
        banner(item).id(item.id).transition(.opacity)
          .homeBannerFrame(expanded: leadingBanner)
          .contentShape(Rectangle())
          .simultaneousGesture(
            DragGesture(minimumDistance: 20).onEnded { gesture in
              let delta = gesture.translation
              guard abs(delta.width) > abs(delta.height) else { return }
              stopped = true
              move(to: (page ?? 0) + (delta.width < 0 ? 1 : -1))
            }
          )
          .accessibilityAdjustableAction { direction in
            stopped = true
            move(to: (page ?? 0) + (direction == .increment ? 1 : -1))
          }
      } else if items.count > 1 {
        ScrollView(.horizontal) {
          LazyHStack(spacing: 0) {
            // The two end pages allow paging across the last/first boundary in both directions.
            ForEach(-1..<(items.count + 1), id: \.self) { pos in
              banner(items[HomeArtwork.index(pos, count: items.count)])
                .containerRelativeFrame(.horizontal).id(pos)
                .accessibilityHidden(pos < 0 || pos == items.count)
            }
          }.scrollTargetLayout()
        }
        .scrollIndicators(.hidden)
        .scrollTargetBehavior(.paging)
        .scrollPosition(id: $page, anchor: .center)
        .onScrollPhaseChange { _, phase in
          if phase == .interacting { stopped = true }
          if phase == .idle, let page, !items.indices.contains(page) {
            self.page = HomeArtwork.index(page, count: items.count)
          }
        }
        .onChange(of: items.count) {
          page = HomeArtwork.index(page ?? 0, count: items.count)
        }
        .homeBannerFrame(expanded: leadingBanner)
      } else {
        banner(item).homeBannerFrame(expanded: leadingBanner)
      }
    #endif
  }

  #if os(macOS)
    private func spotlightText(_ item: Clip, tint: Color, size: CGSize) -> some View {
      VStack(alignment: .leading, spacing: 15) {
        if !item.libraryName.isEmpty {
          Label(item.libraryName, systemImage: "play.rectangle.on.rectangle.fill")
            .font(.headline).foregroundStyle(tint).lineLimit(1)
        }
        headline(item)
        if !item.summary.isEmpty && size.width > 630 && size.height > 325 {
          Text(item.summary).font(.body).lineSpacing(4).lineLimit(2)
            .foregroundStyle(ink.opacity(0.78))
        }
        bannerActions(item).frame(maxWidth: 240).padding(.top, 6)
      }
    }
    private func spotlight(_ item: Clip) -> some View {
      let base = Cinema.surface(scheme)
      let tint = style.accent ?? Cinema.tint(scheme)
      let wide = item.backdrop(store.client).map { !unavailable.contains($0) } ?? false
      return GeometryReader { box in
        let inset: CGFloat = box.size.width < 680 ? 20 : 36
        let artWidth = box.size.width * 0.74
        ZStack(alignment: .leading) {
          LinearGradient(
            colors: [tint.opacity(0.08), tint.opacity(0.19)], startPoint: .topLeading,
            endPoint: .bottomTrailing
          )
          .background(base)
          if wide {
            CinemaImage(client: store.client, item: item, onFailure: { unavailable.insert($0) })
              .frame(width: artWidth, height: box.size.height)
              .overlay(
                LinearGradient(
                  stops: [
                    .init(color: base, location: 0),
                    .init(color: base.opacity(0.92), location: 0.24),
                    .init(color: base.opacity(0.09), location: 0.67),
                    .init(color: .clear, location: 1),
                  ], startPoint: .leading, endPoint: .trailing)
              )
              .frame(maxWidth: .infinity, alignment: .trailing)
              .background(base)
          } else {
            PosterCover(client: store.client, clip: item)
              .frame(width: min(box.size.height * 0.48, box.size.width * 0.32))
              .padding(.trailing, box.size.width * 0.08).padding(.bottom, 18)
              .frame(maxWidth: .infinity, alignment: .trailing)
          }
          spotlightText(item, tint: tint, size: box.size)
            .frame(
              width: min(
                box.size.width - inset * 2, max(230, box.size.width * (wide ? 0.41 : 0.49))),
              alignment: .leading
            )
            .padding(.leading, inset)
        }.frame(width: box.size.width, height: box.size.height)
          .clipShape(.rect(cornerRadius: 22))
          .overlay(RoundedRectangle(cornerRadius: 22).strokeBorder(ink.opacity(0.07)))
      }.padding(.horizontal, Cinema.inset).padding(.top, 12)
    }
  #endif

  private func bannerActions(_ item: Clip) -> some View {
    HStack(spacing: 10) {
      play(item)
      details(item)
    }
  }
}

extension FeatureBanner {
  #if os(iOS)
    private func banner(_ item: Clip) -> some View {
      VStack(alignment: .leading, spacing: 14) {
        headline(item)
        bannerActions(item)
      }
      .padding(.horizontal, Cinema.inset).padding(.bottom, items.count > 1 ? 30 : 12)
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
      .background {
        GeometryReader { proxy in
          let height = proxy.size.height
          let top = proxy.frame(in: .scrollView(axis: .vertical)).minY
          let extra = leadingBanner ? HomeArtwork.extra(height: height) : 0
          let blend = HomeArtwork.blend(extra: extra, top: top, reduced: reduced || !style.motion)
          CinemaImage(
            client: store.client, item: item, extensionHeight: extra, blend: blend,
            onFailure: { unavailable.insert($0) }
          )
          .overlay {
            if scheme == .light {
              LinearGradient(
                stops: [
                  .init(color: .clear, location: 0.40),
                  .init(color: Cinema.surface(.light).opacity(0.32), location: 0.51),
                  .init(color: Cinema.surface(.light).opacity(0.90), location: 0.66),
                  .init(color: Cinema.surface(.light), location: 0.86),
                ], startPoint: .top, endPoint: .bottom)
            } else {
              LinearGradient(
                stops: [
                  .init(color: .black.opacity(0.36), location: 0),
                  .init(color: .clear, location: 0.32),
                  .init(color: Cinema.background.opacity(0.68), location: 0.64),
                  .init(color: Cinema.background, location: 0.9),
                ], startPoint: .top, endPoint: .bottom)
            }
          }
          .overlay(alignment: .top) {
            LinearGradient(
              colors: [.black.opacity(0.32 * blend), .clear],
              startPoint: .top, endPoint: .bottom
            )
            .frame(height: extra + 52)
          }
        }
      }

    }

  #endif

  @ViewBuilder private func headline(_ item: Clip) -> some View {
    Text(item.title.isEmpty ? item.display : item.title)
      .font(.largeTitle.bold()).lineLimit(2).minimumScaleFactor(0.7)
    HStack {
      if !item.cinemaMetadata.isEmpty { Text(item.cinemaMetadata).lineLimit(1) }
      if !item.shelfQuality.isEmpty {
        Text(item.shelfQuality).font(.caption.bold()).padding(3)
          .overlay(RoundedRectangle(cornerRadius: 4).stroke(ink.opacity(0.6)))
      }
    }.font(.subheadline.weight(.medium))
  }

  private func play(_ item: Clip) -> some View {
    NavigationLink {
      DirectPlayback(client: store.client, clip: item)
    } label: {

      Label(
        item.shelfPlayTitle, systemImage: item.playable ? "play.fill" : "exclamationmark.circle"
      ).font(.headline).lineLimit(2)
        .minimumScaleFactor(0.75).frame(maxWidth: .infinity, minHeight: 48)
        .foregroundStyle(scheme == .light ? .white : .black).background(
          style.accent ?? Cinema.tint(scheme), in: .rect(cornerRadius: 14))
    }.disabled(!item.playable).opacity(item.playable ? 1 : 0.5)
  }

  private func details(_ item: Clip) -> some View {
    NavigationLink {
      BannerDetail(client: store.client, item: item)
    } label: {

      CinemaCircle(title: "影片详情", icon: "info.circle")
    }
  }

  @ViewBuilder private func controls(_ current: Int) -> some View {
    if items.count > 1 {
      HStack(spacing: 0) {
        if items.count <= 8 {
          ForEach(items.indices, id: \.self) { pos in
            Button {
              stopped = true
              move(to: pos)
            } label: {
              Capsule().fill(ink.opacity(current == pos ? 1 : 0.42))
                .frame(width: current == pos ? 18 : 5, height: 5)
                .frame(width: 26, height: 28).contentShape(Rectangle())
            }.accessibilityLabel("第 \(pos + 1) 张，共 \(items.count) 张")
          }
        } else {
          Button("上一张", systemImage: "chevron.left") {
            stopped = true
            move(to: current - 1)
          }.labelStyle(.iconOnly).frame(width: 32, height: 28)
          Text("\(current + 1) / \(items.count)").font(.caption.monospacedDigit())
          Button("下一张", systemImage: "chevron.right") {
            stopped = true
            move(to: current + 1)
          }.labelStyle(.iconOnly).frame(width: 32, height: 28)
        }
      }.foregroundStyle(ink).buttonStyle(.plain)

        #if os(macOS)
          .padding(.horizontal, 6).background(Cinema.surface(scheme).opacity(0.93), in: Capsule())
        #else
          .frame(maxWidth: .infinity)
        #endif
    }
  }
}

// The carousel can advance while its navigation destination remains visible.
private struct BannerDetail: View {
  let client: PlaybackClient
  @State var item: Clip
  var body: some View {
    ClipDetail(client: client, library: item.libraryID, clip: item)
  }
}
