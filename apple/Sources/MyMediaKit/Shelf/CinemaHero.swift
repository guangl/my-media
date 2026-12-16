import SwiftUI

extension Clip {
  var cinemaMetadata: String {
    [String(detail("date").prefix(4)), detail("genres"), episodeLabel].filter { !$0.isEmpty }
      .joined(separator: "  ·  ")
  }

  func backdrop(_ client: PlaybackClient) -> URL? {
    let path = detail("backdrop")
    if path.hasPrefix("/images/") { return URL(string: client.address)?.appending(path: path) }
    if path.hasPrefix("https://image.tmdb.org/t/p/w500/") {
      return URL(string: path.replacingOccurrences(of: "/w500/", with: "/w1280/"))
    }
    return nil
  }
}

struct CinemaImage: View {
  let client: PlaybackClient
  let item: Clip
  var width = 960
  var extensionHeight: CGFloat = 0
  var blend: CGFloat = 0
  var body: some View {
    GeometryReader { space in
      let size = space.size
      ZStack {
        LinearGradient(
          colors: [Color.indigo.opacity(0.42), Cinema.background], startPoint: .topTrailing,
          endPoint: .bottomLeading)
        if let url = item.backdrop(client) {
          AsyncImage(url: url) { phase in
            if let image = phase.image {
              if extensionHeight > 0 {
                extended(image, size: size)
              } else {
                image.resizable().scaledToFill()
              }
            } else {
              fallback(size)
            }
          }
        } else {
          fallback(size)
        }
      }.frame(width: size.width, height: size.height).clipped()
    }.accessibilityHidden(true)
  }
  // Sample the visible top strip of the same decoded image, without another network request.
  private func extended(_ image: Image, size: CGSize) -> some View {
    let height = max(1, size.height - extensionHeight)
    let picture = image.resizable().scaledToFill()
      .frame(width: size.width, height: height).clipped()
    return ZStack(alignment: .bottom) {
      picture.frame(height: 48, alignment: .top).clipped()
        .scaleEffect(x: 1.2, y: (extensionHeight + 140) / 48)
        .blur(radius: 28, opaque: true)
        .frame(height: extensionHeight + 64)
        .frame(height: size.height, alignment: .top)
      picture.mask {
        LinearGradient(
          colors: [.black.opacity(1 - blend), .black],
          startPoint: .top, endPoint: UnitPoint(x: 0.5, y: 52 / height))
      }
    }.frame(width: size.width, height: size.height).clipped()
  }

  @ViewBuilder private func fallback(_ size: CGSize) -> some View {
    if item.thumbnail.isEmpty {
      Image(systemName: "film").font(.largeTitle).foregroundStyle(.secondary)
    } else {
      Thumbnail(client: client, clip: item, width: width, fill: true)
        .frame(width: size.width, height: size.height)
        .blur(radius: item.hasPoster ? 32 : 0)
      if item.hasPoster {
        Thumbnail(client: client, clip: item, width: width)
          .frame(width: min(size.width, size.height * 0.67), height: size.height * 0.94)
          .frame(maxWidth: .infinity, alignment: size.width > size.height ? .trailing : .center)
      }
    }
  }
}

struct PlayPill: View {
  let title: String
  var body: some View {
    Label(title, systemImage: "play.fill").font(.headline)
      .padding(.horizontal, 24).frame(minWidth: 118, minHeight: 44)
      .foregroundStyle(.black).background(.white, in: Capsule())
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
    #if os(iOS)
      scheme == .light ? .black : .white
    #else
      .white
    #endif
  }
  @Environment(\.cinemaStyle) private var style
  let store: ShelfStore
  let items: [Clip]
  var leadingBanner = false
  var featuredID: Binding<String> = .constant("")
  @State private var index = 0
  @State private var adding = false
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
      let current = index % items.count
      let item = items[current]
      banner(item)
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
        .task(id: rotating) {
          guard rotating else { return }
          while !Task.isCancelled {
            do { try await Task.sleep(for: .seconds(8)) } catch { return }
            index = (index + 1) % items.count
          }
        }
    }
  }

  #if os(macOS)
    private func banner(_ item: Clip) -> some View {
      VStack(alignment: .leading, spacing: 14) {
        if !item.shelfTime.isEmpty {
          Label("上次观看", systemImage: "clock.arrow.circlepath").font(.headline)
        }
        headline(item)
        if !item.summary.isEmpty {
          Text(item.summary).font(.system(size: 16)).lineSpacing(5).lineLimit(2)
        }
        HStack(spacing: 10) {
          play(item)
          details(item)
          let saved = store.data.favorites.contains { $0.kind == "work" && $0.itemID == item.id }
          Button {
            Task { await store.change(saved ? "unfavorite" : "favorite", favorite: .work(item)) }
          } label: {
            CinemaCircle(title: saved ? "取消收藏" : "收藏", icon: saved ? "heart.fill" : "heart")
              .foregroundStyle(saved ? Cinema.accent : Color.white)
          }
        }.padding(.top, 6)
      }
      .frame(maxWidth: 510, alignment: .leading)
      .padding(.horizontal, 32).padding(.top, 32).padding(.bottom, 56).frame(
        maxWidth: .infinity, minHeight: 316, alignment: .leading
      )
      .background {
        CinemaImage(client: store.client, item: item)
          .overlay {
            LinearGradient(
              stops: [
                .init(color: .black.opacity(0.94), location: 0),
                .init(color: .black.opacity(0.7), location: 0.4),
                .init(color: .black.opacity(0.08), location: 0.9),
              ], startPoint: .leading, endPoint: .trailing)
          }
      }.clipShape(.rect(cornerRadius: 20))
    }
  #else
    private func banner(_ item: Clip) -> some View {
      VStack(alignment: .leading, spacing: 14) {
        headline(item)
        HStack(spacing: 10) {
          play(item)
          details(item)
        }
      }
      .padding(.horizontal, Cinema.inset).padding(.bottom, items.count > 1 ? 30 : 12)
      .frame(maxWidth: .infinity, alignment: .leading)
      .homeBannerFrame(expanded: leadingBanner)
      .background {
        GeometryReader { proxy in
          let height = proxy.size.height
          let top = proxy.frame(in: .scrollView(axis: .vertical)).minY
          let extra = leadingBanner ? HomeArtwork.extra(height: height) : 0
          let blend = HomeArtwork.blend(extra: extra, top: top, reduced: reduced || !style.motion)
          CinemaImage(client: store.client, item: item, extensionHeight: extra, blend: blend)
            .overlay {
              if scheme == .light {
                LightArtworkFade()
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
      .simultaneousGesture(
        DragGesture(minimumDistance: 28).onEnded { value in
          let offset = value.translation.width
          guard items.count > 1, abs(offset) > abs(value.translation.height) else { return }
          stopped = true
          index = (index + items.count + (offset < 0 ? 1 : -1)) % items.count
        })
    }
  #endif

  @ViewBuilder private func headline(_ item: Clip) -> some View {
    Text(item.title.isEmpty ? item.display : item.title)
      .font(.largeTitle.bold()).lineLimit(2).minimumScaleFactor(0.7)
    HStack {
      #if os(iOS)
        let metadata = [String(item.detail("date").prefix(4)), item.detailTags]
          .filter { !$0.isEmpty }.joined(separator: "  ·  ")
        if !metadata.isEmpty { Text(metadata).lineLimit(1) }
      #else
        if !item.cinemaMetadata.isEmpty { Text(item.cinemaMetadata).lineLimit(2) }
      #endif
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
      #if os(macOS)
        PlayPill(title: item.shelfPlayTitle).lineLimit(2)
      #else
        Label(
          item.shelfPlayTitle, systemImage: item.playable ? "play.fill" : "exclamationmark.circle"
        ).font(.headline).lineLimit(2)
          .minimumScaleFactor(0.75).frame(maxWidth: .infinity, minHeight: 48)
          .foregroundStyle(scheme == .light ? .white : .black).background(
            Cinema.tint(scheme), in: .rect(cornerRadius: 14))
      #endif
    }.disabled(!item.playable).opacity(item.playable ? 1 : 0.5)
  }

  private func details(_ item: Clip) -> some View {
    NavigationLink {
      ClipDetail(client: store.client, library: item.libraryID, clip: item)
    } label: {
      #if os(macOS)
        Text("查看详情").font(.headline).padding(.horizontal, 18).frame(height: 44)
          .background(.white.opacity(0.15), in: Capsule())
      #else
        CinemaCircle(title: "影片详情", icon: "info.circle")
      #endif
    }
  }

  @ViewBuilder private func controls(_ current: Int) -> some View {
    if items.count > 1 {
      HStack(spacing: 0) {
        if items.count <= 8 {
          ForEach(items.indices, id: \.self) { pos in
            Button {
              stopped = true
              index = pos
            } label: {
              Capsule().fill(ink.opacity(current == pos ? 1 : 0.42))
                .frame(width: current == pos ? 18 : 5, height: 5)
                .frame(width: 26, height: 28).contentShape(Rectangle())
            }.accessibilityLabel("第 \(pos + 1) 张，共 \(items.count) 张")
          }
        } else {
          Button("上一张", systemImage: "chevron.left") {
            stopped = true
            index = (current + items.count - 1) % items.count
          }.labelStyle(.iconOnly).frame(width: 32, height: 28)
          Text("\(current + 1) / \(items.count)").font(.caption.monospacedDigit())
          Button("下一张", systemImage: "chevron.right") {
            stopped = true
            index = (current + 1) % items.count
          }.labelStyle(.iconOnly).frame(width: 32, height: 28)
        }
      }.foregroundStyle(ink).buttonStyle(.plain)
        #if os(macOS)
          .padding(14)
        #else
          .frame(maxWidth: .infinity)
        #endif
    }
  }
}

#if os(iOS)
  struct LightArtworkFade: View {
    var body: some View {
      let surface = Cinema.surface(.light)
      LinearGradient(
        stops: [
          .init(color: .black.opacity(0.25), location: 0),
          .init(color: .clear, location: 0.27),
          .init(color: surface.opacity(0.84), location: 0.56),
          .init(color: surface, location: 0.86),
        ], startPoint: .top, endPoint: .bottom)
    }
  }
#endif

enum HomeArtwork {
  static func height(in viewport: CGFloat, expanded: Bool = true) -> CGFloat {
    let normal = max(340, viewport * 0.55)
    return expanded ? normal + min(120, normal * 0.13 / 0.55) : normal
  }

  static func extra(height: CGFloat) -> CGFloat {
    min(120, height * 0.13 / 0.68)
  }

  static func blend(extra: CGFloat, top: CGFloat, reduced: Bool) -> CGFloat {
    guard extra > 0 else { return 0 }
    if reduced { return 1 }
    let fraction = max(0, min(1, 1 + top / extra))
    return fraction * fraction * (3 - 2 * fraction)
  }
}

extension View {
  func homeBannerFrame(expanded: Bool = true) -> some View {
    #if os(iOS)
      containerRelativeFrame(.vertical, alignment: .bottom) { height, _ in
        HomeArtwork.height(in: height, expanded: expanded)
      }
    #else
      frame(minHeight: 316, alignment: .bottom)
    #endif
  }
}
