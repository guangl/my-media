import SwiftUI

#if os(macOS)
  import AppKit

  // Read the event in window coordinates, including after a Space transition.
  // The probes never take clicks away from native menus, buttons or sliders.
  @MainActor final class PlayerPointer {
    private let regions = NSHashTable<Region>.weakObjects()
    private var monitor: Any?
    var isOverControl: Bool { regions.allObjects.contains { $0.inside } }

    final class Region: NSView {
      var inside = false
      var changed: (Bool) -> Void = { _ in }
      var clicked: () -> Void = {}
      override func hitTest(_ point: NSPoint) -> NSView? { nil }

      func update(_ point: CGPoint?, down: Bool) {
        let over = point.map { bounds.contains(convert($0, from: nil)) } ?? false
        if inside != over {
          inside = over
          changed(over)
        }
        if down && over { clicked() }
      }
    }

    func register(_ region: Region) {
      regions.add(region)
      guard monitor == nil else { return }
      monitor = NSEvent.addLocalMonitorForEvents(
        matching: [.mouseMoved, .leftMouseDragged, .leftMouseDown, .leftMouseUp, .scrollWheel]
      ) { [weak self] event in
        self?.update(window: event.window, point: event.locationInWindow,
          down: event.type == .leftMouseDown)
        return event
      }
    }

    func update(window: NSWindow?, point: CGPoint, down: Bool) {
      for region in regions.allObjects {
        region.update(window != nil && region.window === window ? point : nil, down: down)
      }
    }

    func remove(_ region: Region) {
      regions.remove(region)
      if regions.allObjects.isEmpty, let monitor {
        NSEvent.removeMonitor(monitor)
        self.monitor = nil
      }
    }
  }

  extension EnvironmentValues {
    @Entry var playerPointer: PlayerPointer?
  }

  private struct PointerRegion: NSViewRepresentable {
    let pointer: PlayerPointer
    let changed: (Bool) -> Void
    let clicked: () -> Void

    func makeCoordinator() -> PlayerPointer { pointer }
    func makeNSView(context: Context) -> PlayerPointer.Region {
      let region = PlayerPointer.Region()
      pointer.register(region)
      return region
    }
    func updateNSView(_ region: PlayerPointer.Region, context: Context) {
      region.changed = changed
      region.clicked = clicked
    }
    static func dismantleNSView(_ region: PlayerPointer.Region, coordinator: PlayerPointer) {
      coordinator.remove(region)
    }
  }

  struct PlayerButtonFeedback: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.isEnabled) private var enabled
    @Environment(\.playerPointer) private var pointer
    @State private var hovering = false
    @State private var pulse = 0
    var pressed = false
    var bright = false

    func body(content: Content) -> some View {
      let active = enabled && hovering
      let down = enabled && (pressed || pulse != 0)
      content
        .contentShape(Rectangle())
        .overlay {
          Capsule()
            .fill((bright ? Color.black : .white).opacity(down ? 0.32 : active ? 0.20 : 0))
            .overlay {
              Capsule().strokeBorder(.white.opacity(active ? 0.58 : 0), lineWidth: 1.25)
            }
            .allowsHitTesting(false)
        }
        .scaleEffect(reduced ? 1 : down ? 0.93 : active ? 1.06 : 1)
        .pointerStyle(enabled ? .link : nil)
        .background {
          if let pointer {
            PointerRegion(pointer: pointer, changed: { hovering = $0 }, clicked: {
              if enabled { pulse += 1 }
            }).allowsHitTesting(false)
          }
        }
        .onHover { over in
          if pointer == nil { hovering = over }
        }
        .task(id: pulse) {
          guard pulse != 0 else { return }
          do { try await Task.sleep(for: .milliseconds(200)) } catch { return }
          pulse = 0
        }
        .animation(reduced ? nil : .easeOut(duration: 0.13), value: active)
        .animation(reduced ? nil : .easeOut(duration: 0.08), value: down)
    }
  }

  struct PlayerButtonStyle: ButtonStyle {
    var bright = false
    func makeBody(configuration: Configuration) -> some View {
      configuration.label.modifier(
        PlayerButtonFeedback(pressed: configuration.isPressed, bright: bright))
    }
  }

  private struct TransportStyle: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    var primary = false

    func makeBody(configuration: Configuration) -> some View {
      configuration.label
        .frame(width: primary ? 40 : 34, height: primary ? 40 : 34)
        .foregroundStyle(primary ? Color.black : Color.white)
        .background(.white.opacity(primary ? 0.96 : 0), in: Circle())
        .opacity(enabled ? 1 : 0.36)
        .modifier(PlayerButtonFeedback(pressed: configuration.isPressed, bright: primary))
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
    @State private var hover = false
    var body: some View {
      GeometryReader { proxy in
        let width = max(1, proxy.size.width - 12)
        let played = width * min(1, max(0, value / limit))
        ZStack(alignment: .leading) {
          Capsule().fill(.white.opacity(0.28)).frame(width: width, height: hover ? 5 : 4).offset(
            x: 6)
          Capsule().fill(.white).frame(width: played, height: hover ? 5 : 4).offset(x: 6)
          if showsThumb {
            Circle().fill(.white).frame(width: 12, height: 12).scaleEffect(hover ? 1.18 : 1)
              .offset(x: played)
          }
        }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
          .contentShape(Rectangle()).onHover { hover = $0 }
          .gesture(
            DragGesture(minimumDistance: 0).onChanged { event in
              change(PlayerScrub.seconds(at: event.location.x - 6, width: width, duration: limit))
            }.onEnded { _ in commit() })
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
        let distance = proxy.size.height - point.y
        let bottomInset = distance <= bar.height + 100 ? distance + 24 : 0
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
            // Only the empty material receives this gesture. Sliders and buttons stay independent.
            Color.clear.playerGlass(in: .rect(cornerRadius: 20))
              .contentShape(RoundedRectangle(cornerRadius: 20))
              .gesture(drag)
              .onTapGesture(count: 2) {
                horizontal = 0.5
                vertical = 1
              }
              .allowsWindowActivationEvents()
              .help("拖动播放栏，双击恢复默认位置")
          }
          .overlay(alignment: .top) {
            Capsule().fill(.white.opacity(0.42)).frame(width: 32, height: 3)
              .padding(.top, 5).allowsHitTesting(false)
          }
          .overlay {
            RoundedRectangle(cornerRadius: 20).strokeBorder(.white.opacity(0.22)).allowsHitTesting(
              false)
          }
          .shadow(color: .black.opacity(0.22), radius: 14, y: 5)
          .offset(x: point.x, y: point.y)
          .onChange(of: bottomInset, initial: true) { _, inset in clearance = inset }
      }
      .padding(.horizontal, 18).padding(.bottom, 18).padding(.top, 68)
      .onChange(of: translation != .zero) { _, active in moving = active }
      .onDisappear { moving = false }
    }
  }

  extension PlayerScreen {
    func timeline(_ info: SessionInfo) -> some View {
      HStack {
        Text(Self.playbackTime(scrub.position(current: player.current)))
        PlayerRail(
          value: scrub.position(current: player.current), limit: max(1, info.duration),
          label: "播放进度", step: Double(skip), change: { scrub.move(to: $0) },
          commit: {
            if let destination = scrub.edit(false, current: player.current) {
              player.seek(destination)
            }
          })
        Text("−" + Self.playbackTime(info.duration - scrub.position(current: player.current)))
      }.font(.system(size: 12, weight: .medium).monospacedDigit())
        .task(id: dragging ? Int(scrub.target) : -1) {
          if let file = player.offline?.file {
            guard dragging else { return }
            do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
            let frame = await LocalPreview.shared.frame(file, at: scrub.target)
            guard !Task.isCancelled, dragging else { return }
            scrub.localFrame = frame
          } else if let url = await scrub.previewURL(client: client, info: info), !Task.isCancelled
          {
            scrub.preview = url
          }
        }
    }

    func desktopControls(_ info: SessionInfo) -> some View {
      VStack(spacing: 4) {
        ViewThatFits(in: .horizontal) {
          ZStack {
            HStack {
              volumeControls
              Spacer()
              desktopTools(info)
            }
            desktopTransport
          }.frame(minWidth: 580)
          HStack {
            compactVolume
            Spacer()
            desktopTransport
            Spacer()
            desktopTools(info)
          }
          VStack {
            desktopTransport
            HStack(spacing: 14) {
              compactVolume
              desktopTools(info)
            }
          }
        }.buttonStyle(.plain).font(.system(size: 16)).tint(.white)
        timeline(info)
      }.padding(.horizontal, 20).padding(.vertical, 11)
        .frame(maxWidth: 640)
        .onHover {
          hoveringControls = $0
          interaction = Date()
        }
        .onDisappear { hoveringControls = false }
        .modifier(MovablePlayerBar(moving: $repositioning, clearance: $desktopClearance))
        .foregroundStyle(.white)
    }

    private func seekIcon(_ forward: Bool) -> some View {
      Image(systemName: forward ? "goforward" : "gobackward")
        .font(.system(size: 28)).overlay {
          Text(String(skip)).font(.system(size: 10, weight: .bold)).offset(y: 2)
        }
        .frame(width: 50, height: 50)
        .accessibilityLabel((forward ? "前进" : "后退") + String(skip) + "秒")
    }

    private var desktopTransport: some View {
      HStack(spacing: 8) {
        if queue.count > 1 {
          Button(movieSet ? "上一部" : "上一集", systemImage: "backward.end.fill") {
            if let row = neighbor(-1) { select(row) }
          }.disabled(neighbor(-1) == nil)
        }
        Button {
          player.seek(player.current - Double(skip))
        } label: {
          seekIcon(false).scaleEffect(0.72).frame(width: 30, height: 32)
        }
        Button(player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill")
        {
          interaction = Date()
          player.pause(!player.paused)
        }.font(.system(size: 18, weight: .semibold)).buttonStyle(TransportStyle(primary: true))
        Button {
          player.seek(player.current + Double(skip))
        } label: {
          seekIcon(true).scaleEffect(0.72).frame(width: 30, height: 32)
        }
        if queue.count > 1 {
          Button(movieSet ? "下一部" : "下一集", systemImage: "forward.end.fill") {
            if let row = neighbor(1) { select(row) }
          }.disabled(neighbor(1) == nil)
        }
      }.labelStyle(.iconOnly).buttonStyle(TransportStyle())
    }

    private var compactVolume: some View {
      Button("音量", systemImage: volume == 0 ? "speaker.slash" : "speaker.wave.2") {
        showingVolume.toggle()
      }.labelStyle(.iconOnly).buttonStyle(TransportStyle()).help("音量")
        .popover(isPresented: $showingVolume) {
          volumeControls.padding().foregroundStyle(.white).playerGlass(in: .rect(cornerRadius: 14))
        }
    }

    private var volumeControls: some View {
      HStack(spacing: 4) {
        Text(volume.formatted(.percent.precision(.fractionLength(0))))
          .font(.callout.monospacedDigit()).frame(width: 44)
        PlayerRail(
          value: volume, limit: 1, label: "音量", step: 0.05, change: { volume = $0 }, commit: {},
          showsThumb: false
        ).frame(width: 92)
        Button(
          volume == 0 ? "恢复音量" : "静音", systemImage: volume == 0 ? "speaker.slash" : "speaker.wave.2"
        ) {
          SessionControls.toggleMute(volume: &volume, previous: &previousVolume)
        }
      }.labelStyle(.iconOnly).buttonStyle(TransportStyle())
    }

    private func desktopTools(_ info: SessionInfo) -> some View {
      HStack(spacing: 4) {

        if queue.count > 1 {
          Menu("选集", systemImage: "list.bullet") {
            ForEach(queue, id: \.id) { row in
              Button(row.display) { select(row) }.disabled(row.id == clip.id)
            }
          }.frame(width: 34, height: 34).modifier(PlayerButtonFeedback()).help("选集")
        }
        if player.floating != nil {
          Button("画中画", systemImage: "pip") { player.toggleWindow() }.buttonStyle(TransportStyle())
            .help("画中画")
        }
        Button(
          fullscreen ? "退出全屏" : "进入全屏",
          systemImage: fullscreen ? "arrow.down.right.and.arrow.up.left" : "viewfinder"
        ) {
          toggleFullscreen()
        }.buttonStyle(TransportStyle()).help(fullscreen ? "退出全屏" : "进入全屏")
        Menu("播放控制", systemImage: "gearshape") {
          Menu("播放速度") { speedMenu }
          Menu("定时退出") {
            ForEach([15, 30, 45, 60], id: \.self) { minutes in
              Button("\(minutes) 分钟") { sleep = Date().addingTimeInterval(Double(minutes * 60)) }
            }
            if sleep != nil { Button("取消定时") { sleep = nil } }
          }
          Button(player.hasDiscOptions ? "原盘与输出" : "音频输出") { settings = true }
        }.frame(width: 34, height: 34).modifier(PlayerButtonFeedback()).help("播放控制")
      }.labelStyle(.iconOnly).menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
    }

  }
#endif
