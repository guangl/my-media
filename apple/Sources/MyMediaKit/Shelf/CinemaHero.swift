import SwiftUI

extension Clip {
  var cinemaMetadata: String {
    [String(detail("date").prefix(4)), detailTags].filter { !$0.isEmpty }.joined(separator: "  ·  ")
  }

  func backdrop(_ client: PlaybackClient) -> URL? {
    let path = detail("backdrop")

    if path.hasPrefix("https://image.tmdb.org/t/p/w500/") {
      return URL(string: path.replacingOccurrences(of: "/w500/", with: "/w1280/"))
    }
    return detailImage(path, client: client)
  }

  func availableBackdrop(_ client: PlaybackClient, failed: Set<URL>) -> URL? {
    [backdrop(client), detailImage(detail("backdrop"), client: client)]
      .compactMap { $0 }.first { !failed.contains($0) }
  }
}

struct CinemaImage: View {
  let client: PlaybackClient
  let item: Clip
  var width = 960
  var extensionHeight: CGFloat = 0
  var blend: CGFloat = 0
  var onFailure: ((URL) -> Void)?
  @State private var failed = Set<URL>()
  var body: some View {
    GeometryReader { space in
      let size = space.size
      ZStack {
        LinearGradient(
          colors: [Color.indigo.opacity(0.42), Cinema.background], startPoint: .topTrailing,
          endPoint: .bottomLeading)
        if let url = item.availableBackdrop(client, failed: failed) {
          AsyncImage(url: url) { phase in
            if let image = phase.image {
              if extensionHeight > 0 {
                extended(image, size: size)
              } else {
                image.resizable().scaledToFill()
                  #if os(macOS)
                    .frame(width: size.width, height: size.height, alignment: .top)
                  #endif
              }
            } else {
              if phase.error != nil {
                fallback(size).onAppear {
                  failed.insert(url)
                  if item.availableBackdrop(client, failed: failed) == nil,
                    let original = item.backdrop(client)
                  {
                    onFailure?(original)
                  }
                }
              }
            }
          }
        } else {
          fallback(size)
        }
      }.frame(width: size.width, height: size.height).clipped()
    }.accessibilityHidden(true)
  }
  // Diffuse a second, undistorted copy behind the top edge of the full-resolution image.
  func extended(_ image: Image, size: CGSize) -> some View {
    let height = max(1, size.height - extensionHeight)
    return ZStack(alignment: .bottom) {
      image.resizable().scaledToFill()
        .frame(width: size.width, height: size.height, alignment: .top)
        .clipped().blur(radius: 72, opaque: true)
        .overlay(
          LinearGradient(
            colors: [.black.opacity(0.34), .clear],
            startPoint: .top, endPoint: .center))
      image.resizable().scaledToFill()
        .frame(width: size.width, height: height).clipped()
        .mask {
          LinearGradient(
            stops: [
              .init(color: .black.opacity(1 - blend), location: 0),
              .init(color: .black.opacity(1 - 0.56 * blend), location: 0.38),
              .init(color: .black, location: 1),
            ], startPoint: .top, endPoint: UnitPoint(x: 0.5, y: 68 / height))
        }
    }.frame(width: size.width, height: size.height).clipped()
  }

  @ViewBuilder private func fallback(_ size: CGSize) -> some View {
    if item.thumbnail.isEmpty {
      Image(systemName: "film").font(.largeTitle).foregroundStyle(.secondary)
    } else {
      Thumbnail(client: client, clip: item, width: width, fill: !item.hasPoster)
        .frame(width: size.width, height: size.height).clipped()
    }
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
  var body: some View {
    Label(title, systemImage: icon).labelStyle(.iconOnly).font(.title3)
      .frame(width: 44, height: 44).background(.thinMaterial, in: Circle())
      .overlay(Circle().stroke(.white.opacity(0.18))).help(title)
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
  var featuredID: Binding<String> = .constant("")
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
        .onChange(of: item.id, initial: true) { featuredID.wrappedValue = item.id }
        .foregroundStyle(ink)
        .buttonStyle(.plain)
        .overlay(alignment: .bottomTrailing) { controls(current) }
        .contextMenu {
          Button("加入片单", systemImage: "plus") { adding = true }
          if style.motion && items.count > 1 && !reduced && !voiceOver {
            Button(stopped ? "开始轮播" : "暂停轮播") { stopped.toggle() }
          }
        }
        .sheet(isPresented: $adding) { PlaylistDestination(store: store, items: [item.id]) }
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
    let animated = style.motion && !reduced
    if animated {
      withAnimation(.smooth(duration: 0.42)) { page = target }
      return
    }
    page = HomeArtwork.index(target, count: items.count)
  }

  @ViewBuilder private func carousel(_ item: Clip) -> some View {
    #if os(macOS)
      Group {
        if let url = item.backdrop(store.client), !unavailable.contains(url) {
          banner(item)
        } else {
          GeometryReader { box in
            HStack(spacing: 32) {
              PosterCover(client: store.client, clip: item)
                .frame(width: min(box.size.height * 0.50, box.size.width * 0.29))
              VStack(alignment: .leading, spacing: 16) {
                headline(item)
                if !item.summary.isEmpty && box.size.width > 650 {
                  Text(item.summary).lineLimit(3).lineSpacing(4).foregroundStyle(.secondary)
                }
                bannerActions(item).frame(maxWidth: 300)
              }.frame(maxWidth: .infinity, alignment: .leading)
            }.padding(.horizontal, Cinema.inset).padding(.bottom, 24)
              .frame(maxWidth: 940).frame(maxWidth: .infinity, maxHeight: .infinity)
          }.background(
            LinearGradient(
              colors: [
                (style.accent ?? Cinema.tint(scheme)).opacity(0.13), Cinema.surface(scheme),
              ], startPoint: .topLeading, endPoint: .bottom))
        }
      }.id(item.id).transition(.opacity).homeBannerFrame(expanded: leadingBanner)
    #else
      if items.count > 1 {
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

  private func bannerActions(_ item: Clip) -> some View {
    HStack(spacing: 10) {
      play(item)
      details(item)
    }
  }
  private func banner(_ item: Clip) -> some View {
    VStack(alignment: .leading, spacing: 14) {
      headline(item)
      bannerActions(item)
    }
    #if os(macOS)
      .frame(maxWidth: 640, alignment: .leading)
    #endif
    .padding(.horizontal, Cinema.inset).padding(.bottom, items.count > 1 ? 30 : 12)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
    .background {
      GeometryReader { proxy in
        let height = proxy.size.height
        let top = proxy.frame(in: .scrollView(axis: .vertical)).minY
        #if os(macOS)
          let extra: CGFloat = 0
        #else
          let extra = leadingBanner ? HomeArtwork.extra(height: height) : 0
        #endif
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

        .frame(maxWidth: .infinity)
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
