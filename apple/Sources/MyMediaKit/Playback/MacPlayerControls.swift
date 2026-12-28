import MyMediaUI
import SwiftUI

#if os(macOS)
  import AppKit

  enum DesktopPanel: Hashable {
    case episodes, speed, timer
  }

  private struct BarAnchors: PreferenceKey {
    static let defaultValue: [DesktopPanel?: Anchor<CGRect>] = [:]
    static func reduce(
      value: inout [DesktopPanel?: Anchor<CGRect>],
      nextValue: () -> [DesktopPanel?: Anchor<CGRect>]
    ) {
      value.merge(nextValue(), uniquingKeysWith: { _, latest in latest })
    }
  }

  extension View {
    fileprivate func barAnchor(_ panel: DesktopPanel?) -> some View {
      transformAnchorPreference(key: BarAnchors.self, value: .bounds) { $0[panel] = $1 }
    }
  }

  struct PlayerRail: View {
    let value: Double
    let limit: Double
    let label: String
    let step: Double
    let change: (Double) -> Void
    let commit: () -> Void
    var showsThumb = true
    var marks: TimelineMarks?
    var preview: ((Double?) -> Void)?
    @State private var hover = false
    var body: some View {
      GeometryReader { proxy in
        let width = max(1, proxy.size.width - 12)
        let played = width * min(1, max(0, value / limit))
        ZStack(alignment: .leading) {
          Capsule().fill(.white.opacity(0.28)).frame(width: width, height: hover ? 5 : 4).offset(
            x: 6)
          Capsule().fill(.white).frame(width: played, height: hover ? 5 : 4).offset(x: 6)
          if let marks { marks.frame(width: width, height: 6).offset(x: 6) }
          if showsThumb {
            Circle().fill(.white).frame(width: 12, height: 12).scaleEffect(hover ? 1.18 : 1)
              .offset(x: played)
          }
        }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
          .contentShape(Rectangle()).onHover { hover = $0 }
          .onContinuousHover { phase in
            switch phase {
            case .active(let point):
              preview?(PlayerScrub.seconds(at: point.x - 6, width: width, duration: limit))
            case .ended: preview?(nil)
            }
          }
          .gesture(
            DragGesture(minimumDistance: 0).onChanged { event in
              change(PlayerScrub.precise(event, width: width, duration: limit, inset: 6))
            }.onEnded { event in
              change(PlayerScrub.precise(event, width: width, duration: limit, inset: 6))
              commit()
            })
      }.frame(height: 22)
        .accessibilityElement().accessibilityLabel(label)
        .accessibilityValue((value / limit).formatted(.percent.precision(.fractionLength(0))))
        .accessibilityAdjustableAction { direction in
          change(min(limit, max(0, value + (direction == .increment ? step : -step))))
          commit()
        }
    }
  }

  struct ControlBarPlacement {
    let travel: CGSize

    init(canvas: CGSize, bar: CGSize) {
      travel = CGSize(
        width: max(0, canvas.width - bar.width), height: max(0, canvas.height - bar.height))
    }

    func position(anchor: CGPoint, translation: CGSize) -> CGPoint {
      CGPoint(
        x: min(travel.width, max(0, anchor.x * travel.width + translation.width)),
        y: min(travel.height, max(0, anchor.y * travel.height + translation.height)))
    }

    func captionInset(at point: CGPoint, barHeight: CGFloat) -> CGFloat {
      // A floating bar can cover dialogue even well above the bottom margin.
      guard barHeight > 0, point.y >= travel.height / 2 else { return 0 }
      return travel.height - point.y + barHeight + 18 + 12
    }

    func anchor(after translation: CGSize, from anchor: CGPoint) -> CGPoint {
      let point = position(anchor: anchor, translation: translation)
      return CGPoint(
        x: travel.width > 0 ? point.x / travel.width : anchor.x,
        y: travel.height > 0 ? point.y / travel.height : anchor.y)
    }
  }

  private struct MovablePlayerBar: ViewModifier {
    @AppStorage("playerBar.horizontal") private var horizontal = 0.5
    @AppStorage("playerBar.vertical") private var vertical = 1.0
    @GestureState private var translation = CGSize.zero
    @State private var bar = CGSize.zero
    @Binding var moving: Bool
    @Binding var clearance: CGFloat

    func body(content: Content) -> some View {
      GeometryReader { proxy in
        let placement = ControlBarPlacement(canvas: proxy.size, bar: bar)
        let anchor = CGPoint(x: horizontal, y: vertical)
        let point = placement.position(anchor: anchor, translation: translation)
        let bottomInset = placement.captionInset(at: point, barHeight: bar.height)
        let drag = DragGesture(minimumDistance: 3, coordinateSpace: .global)
          .updating($translation) { value, state, _ in state = value.translation }
          .onEnded { value in
            let next = placement.anchor(after: value.translation, from: anchor)
            horizontal = next.x
            vertical = next.y
          }
        content
          .onGeometryChange(for: CGSize.self) {
            $0.size
          } action: {
            bar = $0
          }
          .background {
            // Drag the margins without intercepting the timeline.
            Color.black.opacity(0.42)
              .clipShape(.rect(cornerRadius: 20))
              .playerGlass(in: .rect(cornerRadius: 20))
              .contentShape(RoundedRectangle(cornerRadius: 20))
              .gesture(drag)
              .onTapGesture(count: 2) {
                horizontal = 0.5
                vertical = 1
              }
              .allowsWindowActivationEvents()
              .help("拖动播放栏，双击恢复默认位置")
          }
          .overlay {
            RoundedRectangle(cornerRadius: 20).strokeBorder(.white.opacity(0.13))
              .allowsHitTesting(false)
          }
          .shadow(color: .black.opacity(0.28), radius: 16, y: 6)
          .offset(x: point.x, y: point.y)
          .onChange(of: bottomInset, initial: true) { _, inset in clearance = inset }
      }
      .padding(.horizontal, 18).padding(.bottom, 18).padding(.top, 68)
      .onChange(of: translation != .zero) { _, active in moving = active }
      .onDisappear { moving = false }
    }
  }

  extension PlayerScreen {
    var desktopPanel: DesktopPanel? {
      if choosingEpisode { return .episodes }
      if showingSpeed { return .speed }
      return phonePanel == .timer ? .timer : nil
    }

    func setDesktopPanel(_ panel: DesktopPanel?) {
      choosingEpisode = panel == .episodes
      showingSpeed = panel == .speed
      phonePanel = panel == .timer ? .timer : nil
    }

    func toggleDesktopPanel(_ panel: DesktopPanel) {
      setDesktopPanel(desktopPanel == panel ? nil : panel)
    }

    @ViewBuilder private func desktopMenu(_ panel: DesktopPanel) -> some View {
      switch panel {
      case .episodes: episodeOptions(queue).menu
      case .speed: optionsDrawer(.speed).menu
      case .timer: optionsDrawer(.timer).menu
      }
    }

    @ViewBuilder var desktopContextMenu: some View {
      if !locked {
        Button(player.paused ? "播放" : "暂停") { player.pause(!player.paused) }
        Button("从头播放") {
          player.seek(0)
          player.pause(false)
        }
        if let previous = neighbor(-1) { Button(movieSet ? "上一部" : "上一集") { select(previous) } }
        if let next = neighbor(1) { Button(movieSet ? "下一部" : "下一集") { select(next) } }
        Divider()
        Button("增大音量") { volume = min(1, volume + 0.05) }
        Button("减小音量") { volume = max(0, volume - 0.05) }
        Button(volume == 0 ? "恢复音量" : "静音") {
          SessionControls.toggleMute(volume: &volume, previous: &previousVolume)
        }
        if player.floating != nil { Button("画中画") { player.toggleWindow() } }
        Button("全屏切换") { toggleFullscreen() }
        Button("锁定屏幕") { locked = true }
        Button("选集") { toggleDesktopPanel(.episodes) }.disabled(queue.count < 2)
        discOptions
        Button("快捷键") { showingKeys = true }
      }
    }

    func timeline(_ info: SessionInfo) -> some View {
      HStack {
        Text(Self.playbackTime(scrub.position(current: player.current)))
        PlayerRail(
          value: scrub.position(current: player.current), limit: max(1, info.duration),
          label: "播放进度", step: Double(skip), change: { scrub.move(to: $0) },
          commit: {
            if let destination = scrub.edit(false, current: player.current) {
              player.jumpTo(destination)
            }
          }, marks: TimelineMarks(model: player), preview: { hoverTime = $0 })
        timeButton(info)
      }.font(.system(size: 12, weight: .medium).monospacedDigit())
        .task(id: previewPosition.map { Int($0) }) { await loadPreview(info) }
    }

    private func episodeButton(_ direction: Int) -> some View {
      let next = direction > 0
      let label = movieSet ? (next ? "下一部" : "上一部") : (next ? "下一集" : "上一集")
      let target = neighbor(direction)
      return Button(label, systemImage: next ? "forward.end.fill" : "backward.end.fill") {
        if let target { select(target) }
      }.disabled(target == nil).help(label)
    }

    private var desktopVolume: some View {
      let label = volume == 0 ? "恢复音量" : "静音"
      return HStack(spacing: 2) {
        Button(label, systemImage: volume == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill") {
          SessionControls.toggleMute(volume: &volume, previous: &previousVolume)
        }.help(label)
        ViewThatFits(in: .horizontal) {
          PlayerRail(
            value: volume, limit: 1, label: "音量", step: 0.05, change: { volume = $0 },
            commit: {}
          ).frame(width: 86).help("音量 " + volume.formatted(.percent))
          Color.clear.frame(width: 0, height: 0)
        }
      }
    }

    private var desktopTransport: some View {
      let multiple = queue.count > 1
      let label = player.paused ? "播放" : "暂停"
      return HStack(spacing: 10) {
        if multiple { episodeButton(-1) }
        Button(label, systemImage: player.paused ? "play.fill" : "pause.fill") {
          interaction = Date()
          player.pause(!player.paused)
        }.buttonStyle(TransportStyle(primary: true)).help(label)
        if multiple { episodeButton(1) }
      }.font(.system(size: 18, weight: .semibold))
    }

    private var desktopTools: some View {
      HStack(spacing: 2) {
        if episodes.count > 1 || paged {
          Button("选集", systemImage: "list.bullet") { toggleDesktopPanel(.episodes) }
            .help("选集").barAnchor(.episodes)
        }
        PlaybackRateButton(
          showingSpeed: Binding(get: { showingSpeed }, set: { _ in toggleDesktopPanel(.speed) }),
          choices: rateChoices
        ).barAnchor(.speed)
        Button(
          "定时关闭",
          systemImage: sleep == nil && remainingEpisodes == nil ? "timer" : "timer.circle.fill"
        ) {
          toggleDesktopPanel(.timer)
        }.help("定时关闭").barAnchor(.timer)
        let label = fullscreen ? "退出全屏" : "进入全屏"
        Button(
          label,
          systemImage: fullscreen
            ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right"
        ) { toggleFullscreen() }.help(label)
      }.fixedSize()
    }

    private var desktopAudio: some View {
      HStack(spacing: 10) {
        desktopVolume
        if player.floating != nil {
          Button("画中画", systemImage: "pip") { player.toggleWindow() }.help("画中画")
        }
      }
    }

    func desktopControls(_ info: SessionInfo) -> some View {
      VStack(spacing: 6) {
        timeline(info)
        ViewThatFits(in: .horizontal) {
          HStack(spacing: 0) {
            desktopAudio
            Spacer()
            desktopTools
          }.frame(minWidth: 480).overlay { desktopTransport }
          HStack(spacing: 4) {
            desktopAudio
            Spacer(minLength: 0)
            desktopTransport
            Spacer(minLength: 0)
            desktopTools
          }
          VStack(spacing: 4) {
            desktopTransport
            HStack {
              desktopAudio
              Spacer(minLength: 0)
              desktopTools
            }
          }
        }
      }
      .labelStyle(.iconOnly).buttonStyle(TransportStyle())
      .font(.system(size: 16)).foregroundStyle(.white).tint(.white)
      .padding(.horizontal, 16).padding(.vertical, 10).frame(maxWidth: 620)
      .onHover {
        hoveringControls = $0
        interaction = Date()
      }
      .onDisappear { hoveringControls = false }
      .barAnchor(nil)
      .modifier(MovablePlayerBar(moving: $repositioning, clearance: $desktopClearance))
      .overlayPreferenceValue(BarAnchors.self) { anchoredMenu($0) }
    }

    @ViewBuilder private func anchoredMenu(_ anchors: [DesktopPanel?: Anchor<CGRect>]) -> some View
    {
      if let panel = desktopPanel, let bar = anchors[nil] {
        GeometryReader { proxy in
          let bounds = proxy[bar]
          let button = proxy[anchors[panel] ?? bar]
          let width = min(
            panel == .episodes ? 320.0 : panel == .speed ? 156.0 : 264.0,
            max(0, proxy.size.width - 24))
          let above = bounds.minY - 22
          let below = proxy.size.height - bounds.maxY - 22
          let opensUp = above >= below
          let height = max(0, max(above, below))
          desktopMenu(panel)
            .frame(width: width, height: height, alignment: opensUp ? .bottom : .top)
            .offset(
              x: max(12, min(button.midX - width / 2, proxy.size.width - width - 12)),
              y: opensUp ? 12 : bounds.maxY + 10)
        }
      }
    }
  }
#endif
