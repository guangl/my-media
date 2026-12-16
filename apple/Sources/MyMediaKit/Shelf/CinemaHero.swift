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
  var body: some View {
    GeometryReader { space in
      let size = space.size
      ZStack {
        LinearGradient(
          colors: [Color.indigo.opacity(0.42), Cinema.background], startPoint: .topTrailing,
          endPoint: .bottomLeading)
        if let url = item.backdrop(client) {
          AsyncImage(url: url) { phase in
            if let image = phase.image { image.resizable().scaledToFill() } else { fallback(size) }
          }
        } else {
          fallback(size)
        }
      }.frame(width: size.width, height: size.height).clipped()
    }.accessibilityHidden(true)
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

struct CinemaHero<Actions: View>: View {
  let client: PlaybackClient
  let item: Clip
  var detail = false
  @ViewBuilder let actions: () -> Actions
  @Environment(\.dynamicTypeSize) private var type
  @ScaledMetric(relativeTo: .largeTitle) private var titleSize: CGFloat = 40
  #if os(macOS)
    private let wide = true
  #else
    private let wide = false
  #endif

  var body: some View {
    VStack(alignment: wide || detail ? .leading : .center, spacing: 10) {
      if detail, let logo = item.detailImage(item.detail("logo"), client: client) {
        AsyncImage(url: logo) { phase in
          if let image = phase.image {
            image.resizable().scaledToFit().frame(maxWidth: 240, maxHeight: 80)
          }
        }.accessibilityHidden(true)
      }
      Text(item.title.isEmpty ? item.display : item.title)
        .font(.system(size: wide ? 58 : titleSize, weight: .bold, design: .serif))
        .lineLimit(type.isAccessibilitySize ? nil : 2).minimumScaleFactor(0.62)
        .multilineTextAlignment(wide || detail ? .leading : .center)
      let original = item.detail("original")
      if !original.isEmpty && original != item.title {
        Text(original.uppercased()).font(.caption.weight(.semibold)).tracking(2).lineLimit(2)
      }
      if !item.cinemaMetadata.isEmpty { Text(item.cinemaMetadata).font(.subheadline).lineLimit(2) }
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 12) { actions() }.fixedSize(horizontal: true, vertical: false)
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 126))], spacing: 12) { actions() }
      }.buttonStyle(.plain).padding(.top, 8)
    }.foregroundStyle(.white)
      .environment(\.colorScheme, .dark)
      .padding(.horizontal, Cinema.inset).padding(.bottom, detail ? 22 : 54)
      .padding(.top, wide ? 88 : 180)
      .frame(
        maxWidth: .infinity, minHeight: wide ? 404 : 416,
        alignment: wide || detail ? .bottomLeading : .bottom
      )
      .background {
        ZStack {
          Cinema.background
          CinemaImage(client: client, item: item).padding(.leading, wide ? 130 : 0)
          if wide {
            LinearGradient(
              stops: [
                .init(color: Cinema.background, location: 0.15),
                .init(color: Cinema.background.opacity(0.78), location: 0.31),
                .init(color: .clear, location: 0.74),
              ], startPoint: .leading, endPoint: .trailing)
          }
          LinearGradient(
            stops: [
              .init(color: .black.opacity(0.35), location: 0), .init(color: .clear, location: 0.32),
              .init(color: .black.opacity(wide ? 0.12 : 0.78), location: 0.69),
              .init(color: Cinema.background, location: 1),
            ], startPoint: .top, endPoint: .bottom)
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

struct FeatureBanner: View {
  @Environment(\.cinemaStyle) private var style
  let store: ShelfStore
  let items: [Clip]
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
      CinemaHero(client: store.client, item: item) {
        NavigationLink {
          PlayerScreen(client: store.client, clip: item, episodes: [item], mode: "auto")
        } label: {
          PlayPill(title: "播放")
        }.disabled(!item.playable).opacity(item.playable ? 1 : 0.5)
        Button {
          adding = true
        } label: {
          CinemaCircle(title: "加入片单", icon: "plus")
        }
        NavigationLink {
          ClipDetail(client: store.client, library: item.libraryID, clip: item)
        } label: {
          CinemaCircle(title: "影片详情", icon: "ellipsis")
        }
      }
      .environment(\.colorScheme, .dark)
      .sheet(isPresented: $adding) { PlaylistDestination(store: store, items: [item.id]) }
      .overlay(alignment: .bottom) { controls(current) }
      .task(id: rotating) {
        while rotating && !Task.isCancelled {
          do { try await Task.sleep(for: .seconds(8)) } catch { return }
          index = (index + 1) % items.count
        }
      }
    }
  }
  @ViewBuilder private func controls(_ current: Int) -> some View {
    if items.count > 1 {
      HStack(spacing: 8) {
        Button {
          stopped = true
          index = (current + items.count - 1) % items.count
        } label: {
          Label("上一张", systemImage: "chevron.left").labelStyle(.iconOnly).frame(
            width: 44, height: 44)
        }
        if items.count <= 8 {
          ForEach(items.indices, id: \.self) { pos in
            Capsule().fill(.white.opacity(current == pos ? 1 : 0.38)).frame(
              width: current == pos ? 18 : 5, height: 5)
          }
        } else {
          Text("\(current+1) / \(items.count)").font(.caption.monospacedDigit())
        }
        Button {
          stopped = true
          index = (current + 1) % items.count
        } label: {
          Label("下一张", systemImage: "chevron.right").labelStyle(.iconOnly).frame(
            width: 44, height: 44)
        }
        if !reduced && !voiceOver {
          Button {
            stopped.toggle()
          } label: {
            Label(stopped ? "开始轮播" : "暂停轮播", systemImage: stopped ? "play.fill" : "pause.fill")
              .labelStyle(.iconOnly).frame(width: 44, height: 44)
          }
        }
      }.foregroundStyle(.white).font(.caption).buttonStyle(.plain)
    }
  }
}
