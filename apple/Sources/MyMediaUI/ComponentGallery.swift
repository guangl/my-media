import Foundation
import SwiftUI

package struct ComponentGallery: View {
  @Environment(\.colorScheme) private var systemScheme
  @State private var appearance: ColorScheme?
  @State private var saved = false
  @State private var disabled = false
  @State private var liked = false
  @State private var loading = false
  @State private var pageState = GalleryState.empty
  @State private var offset = 0
  @State private var selection = "电影"
  @Environment(\.mediaTint) private var custom

  package init() {}

  package var body: some View {
    let scheme = appearance ?? systemScheme
    let accent = MediaPalette.fill(custom, scheme: scheme)
    ScrollView {
      VStack(alignment: .leading, spacing: 22) {
        MediaSettingRow("预览外观") {
          Picker("预览外观", selection: $appearance) {
            Text("跟随").tag(nil as ColorScheme?)
            Text("浅色").tag(ColorScheme.light as ColorScheme?)
            Text("深色").tag(ColorScheme.dark as ColorScheme?)
          }.labelsHidden().pickerStyle(.segmented).frame(width: 186)
        }
        VStack(alignment: .leading, spacing: 8) {
          MediaHeading("播放器")
          GalleryPlayer()
          Text("轻点选集、倍速或定时按钮预览菜单。这里的操作只影响预览。")
            .font(.footnote).foregroundStyle(.secondary)
        }
        section("按钮") { buttons }
        section("媒体卡片") { artwork }
        section("页面状态") {
          Picker("页面状态", selection: $pageState) {
            Text("空列表").tag(GalleryState.empty)
            Text("加载中").tag(GalleryState.loading)
            Text("加载失败").tag(GalleryState.failed)
          }.labelsHidden().pickerStyle(.segmented).frame(maxWidth: 300)
            .frame(maxWidth: .infinity)
          Group {
            switch pageState {
            case .empty:
              MediaFavoritesEmptyState()
            case .loading:
              MediaLoading("正在加载收藏")
            case .failed:
              MediaEmptyState("无法加载收藏", systemImage: "wifi.exclamationmark") {
                Button("重新加载") { pageState = .loading }
              }
            }
          }.frame(maxWidth: .infinity, minHeight: 190)
        }
        section("分页与进度") {
          MediaPager(offset: $offset, more: offset < 100, pageSize: 50)
          HStack {
            let progress = Double(offset + 50) / 150
            MediaMeter(progress, accent: accent, ring: true).frame(width: 22, height: 22)
            MediaMeter(progress, accent: accent)
            Text(progress.formatted(.percent.precision(.fractionLength(0)))).monospacedDigit()
          }
        }
        section("导航") {
          ForEach(["电影", "剧集", "番剧"], id: \.self) { title in
            Button {
              selection = title
            } label: {
              MediaNavigationLabel(
                title, icon: title == "电影" ? "film" : "tv",
                selected: selection == title, tint: accent)
            }.buttonStyle(MediaCardButtonStyle()).accessibilityAddTraits(
              selection == title ? .isSelected : [])
          }
        }
      }.padding(18).frame(maxWidth: 720)
        .frame(maxWidth: .infinity)
    }
    .background(MediaPalette.surface(scheme))
    .foregroundStyle(.primary).tint(accent)
    .environment(\.colorScheme, scheme)
  }

  private func section(_ title: String, @ViewBuilder content: () -> some View)
    -> some View
  {
    VStack(alignment: .leading, spacing: 8) {
      MediaHeading(title)
      VStack(alignment: .leading, spacing: MediaMetrics.gap) { content() }
        .frame(maxWidth: .infinity, alignment: .leading).mediaCard()
    }
  }

  @ViewBuilder private var buttons: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 10) {
        primaryActions
        secondaryActions
      }.fixedSize()
      VStack(spacing: 10) {
        primaryActions
        secondaryActions
      }
    }.frame(maxWidth: .infinity).disabled(disabled)
    Divider()
    previewToggle("禁用按钮", isOn: $disabled)
  }

  private func previewToggle(_ title: String, isOn: Binding<Bool>) -> some View {
    MediaSettingRow(title) {
      Toggle(title, isOn: isOn).labelsHidden().toggleStyle(.switch)
    }
  }

  private var primaryActions: some View {
    HStack {
      Button(saved ? "已保存" : "保存", systemImage: saved ? "checkmark" : "plus") {
        saved.toggle()
      }.buttonStyle(MediaButtonStyle(.primary))
      Button("重置") {
        saved = false
        liked = false
      }.buttonStyle(MediaButtonStyle())
      Button(liked ? "取消收藏" : "收藏", systemImage: liked ? "heart.fill" : "heart") {
        liked.toggle()
      }.buttonStyle(MediaButtonStyle(.icon))
    }
  }

  private var secondaryActions: some View {
    HStack {
      Button(liked ? "已收藏" : "收藏", systemImage: liked ? "heart.fill" : "heart") {
        liked.toggle()
      }.buttonStyle(MediaButtonStyle(.capsule))
      Button("移除", role: .destructive) {
        saved = false
        liked = false
      }
      .buttonStyle(MediaButtonStyle())
    }
  }

  @ViewBuilder private var artwork: some View {
    HStack(spacing: 14) {
      ArtworkFrame(aspect: 2 / 3, radius: 10) {
        GalleryLandscape().overlay(alignment: .bottom) {
          MediaBadge("4K", symbol: "film")
        }
      }.frame(width: 82)
      VStack(alignment: .leading, spacing: 6) {
        Text("暮色山海").font(.headline)
        Text("第 2 集 · 暮光").font(.subheadline).foregroundStyle(.secondary)
        MediaProgress(0.38)
        Text("已观看 38%").font(.caption).foregroundStyle(.secondary)
      }
    }.redacted(reason: loading ? .placeholder : []).modifier(LoadingPulse(enabled: loading))
    Divider()
    previewToggle("显示加载占位", isOn: $loading)
  }
}

private enum GalleryState { case empty, loading, failed }

private struct GalleryLandscape: View {
  var body: some View {
    Canvas { context, size in
      let width = size.width
      let height = size.height
      let sky = Gradient(colors: [
        Color(red: 0.11, green: 0.16, blue: 0.36), Color(red: 0.65, green: 0.39, blue: 0.52),
        Color(red: 1, green: 0.7, blue: 0.42),
      ])
      context.fill(
        Path(CGRect(origin: .zero, size: size)),
        with: .linearGradient(sky, startPoint: .zero, endPoint: CGPoint(x: 0, y: height * 0.65)))
      let radius = min(width, height) * 0.14
      context.fill(
        Path(
          ellipseIn: CGRect(
            x: width * 0.69 - radius, y: height * 0.36 - radius,
            width: radius * 2, height: radius * 2)),
        with: .color(Color(red: 1, green: 0.85, blue: 0.63)))
      for layer in 0..<4 {
        let depth = CGFloat(layer)
        var path = Path()
        path.move(to: CGPoint(x: 0, y: height))
        for point in 0...100 {
          let offset = CGFloat(point) / 100
          let ridge = sin(offset * 8 + depth * 3) * 0.08 + cos(offset * 18 + depth) * 0.036
          let level = 0.46 + depth * 0.105 + ridge + sin(offset * 70) * 0.009
          path.addLine(to: CGPoint(x: width * offset, y: height * level))
        }
        path.addLine(to: CGPoint(x: width, y: height))
        path.closeSubpath()
        context.fill(
          path,
          with: .color(
            Color(red: 0.05, green: 0.09, blue: 0.2)
              .opacity(0.36 + Double(layer) * 0.19)))
      }
    }.accessibilityHidden(true)
  }
}

private struct GalleryPlayer: View {
  @State private var playing = false
  @State private var position = 42.0
  @State private var previous: Double? = 12
  @State private var dragging = false
  private enum Panel: String {
    case queue = "选集"
    case speed = "播放速度"
    case timer = "定时关闭"
  }
  @State private var panel: Panel?
  @State private var episode = 2
  @State private var speed = 1.0
  @State private var minutes: Int?
  @State private var episodes: Int?
  private let duration = 120.0

  var body: some View {
    VStack(spacing: 10) {
      HStack {
        HStack(spacing: 0) {
          Button("选集", systemImage: "list.bullet") { panel = .queue }
          Button(speed.formatted() + "×") { panel = .speed }.accessibilityLabel("播放速度")
          Button("定时关闭", systemImage: "timer") { panel = .timer }
        }.labelStyle(.iconOnly).playerGlass()
        Spacer()
        Button("重置", systemImage: "arrow.counterclockwise") {
          playing = false
          position = 42
          previous = 12
        }.labelStyle(.iconOnly).frame(width: 44, height: 44).playerGlass()
      }
      Button(playing ? "暂停" : "播放", systemImage: playing ? "pause.fill" : "play.fill") {
        if position >= duration { position = 0 }
        playing.toggle()
      }.font(.title).labelStyle(.iconOnly).shadow(radius: 3)
      HStack {
        Spacer()
        if let previous {
          PlayerActionButton("撤销跳转", icon: "arrow.uturn.backward") {
            position = previous
            self.previous = nil
          }
        } else {
          PlayerActionButton("跳过片头", icon: "forward.end.fill") { seek(position + 20) }
        }
      }
      timeline
    }
    .padding(.horizontal, 16).padding(.top, 12).padding(.bottom, 4)
    .background { GalleryLandscape() }.clipShape(.rect(cornerRadius: MediaMetrics.radius))
    .foregroundStyle(.white).tint(.white)
    #if os(macOS)
      .buttonStyle(TransportStyle())
    #else
      .buttonStyle(PhonePlayerButtonStyle())
    #endif
    .allowsHitTesting(panel == nil)
    .overlay { menu }
    .task(id: playing) {
      while playing && !Task.isCancelled {
        do { try await Task.sleep(for: .milliseconds(100)) } catch { return }
        if !dragging { position = min(duration, position + 0.1 * speed) }
        if position >= duration { playing = false }
      }
    }
  }

  @ViewBuilder private var menu: some View {
    if let panel {
      PlayerDrawer {
        self.panel = nil
      } content: {
        PlayerOptionsList(title: panel.rawValue, initialAnchor: panel == .timer ? .bottom : .top) {
          switch panel {
          case .queue:
            let names = [
              "启程", "回信", "海雾散去后，远处的灯塔亮了", "旧照片", "潮汐", "渡口", "风向", "远山", "夜航", "重逢", "黎明", "返航",
            ]
            ForEach(1...names.count, id: \.self) { number in
              let title = PlayerChoice.episodeTitle(number: String(number), name: names[number - 1])
              PlayerChoice(title: title, selected: episode == number, titleLines: 1) {
                episode = number
                position = 0
                previous = nil
                self.panel = nil
              }
            }
          case .speed:
            ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2], id: \.self) { rate in
              PlayerChoice(title: rate.formatted() + "×", selected: speed == rate) {
                speed = rate
                self.panel = nil
              }
            }
          case .timer:
            PlayerTimerChoices(
              minutes: minutes, episodes: episodes, active: minutes != nil || episodes != nil
            ) {
              minutes = $0
              episodes = $1
              self.panel = nil
            }
          }
        }
      }
    }
  }

  private func seek(_ value: Double) {
    previous = position
    position = min(duration, max(0, value))
  }

  private var timeline: some View {
    HStack(spacing: 10) {
      Text(String(format: "%02d:%02d", Int(position) / 60, Int(position) % 60))
      GeometryReader { proxy in
        let width = max(1, proxy.size.width)
        PhoneTimelineTrack(progress: width * position / duration, dragging: dragging)
          .frame(height: 44).contentShape(Rectangle())
          .gesture(
            DragGesture(minimumDistance: 0).onChanged { value in
              if !dragging { previous = position }
              dragging = true
              position = duration * min(1, max(0, value.location.x / width))
            }.onEnded { _ in dragging = false })
      }.frame(height: 44)
      Text("02:00")
    }.font(.caption.monospacedDigit())
      .accessibilityElement(children: .ignore).accessibilityLabel("播放进度")
      .accessibilityValue("\(Int(position)) 秒")
      .accessibilityAdjustableAction { direction in
        seek(position + (direction == .increment ? 10 : -10))
      }
  }
}
