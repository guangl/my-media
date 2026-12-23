import SwiftUI

#if os(iOS)
  import AVKit
  import MediaPlayer
#endif

struct PhoneControlPressed: PreferenceKey {
  static let defaultValue = false
  static func reduce(value: inout Bool, nextValue: () -> Bool) {
    let next = nextValue()
    value = value || next
  }
}

struct PhonePressFeedback: ViewModifier {
  @Environment(\.accessibilityReduceMotion) private var reduced
  @Environment(\.isEnabled) private var enabled
  let pressed: Bool
  var size: CGFloat = 44

  func body(content: Content) -> some View {
    let down = enabled && pressed
    // Keep the hit area fixed while only the label and highlight animate.
    content
      .frame(minWidth: size, minHeight: size)
      .background {
        Capsule().fill(.white.opacity(down ? 0.32 : 0))
          .overlay { Capsule().strokeBorder(.white.opacity(down ? 0.8 : 0), lineWidth: 1.5) }
      }
      .opacity(enabled ? 1 : 0.36)
      .scaleEffect(down && !reduced ? 0.91 : 1)
      .animation(down || reduced ? nil : .easeOut(duration: 0.25), value: down)
      .contentShape(Rectangle())
      .preference(key: PhoneControlPressed.self, value: down)
  }
}

struct PhonePlayerButtonStyle: ButtonStyle {
  var size: CGFloat = 44

  func makeBody(configuration: Configuration) -> some View {
    configuration.label.modifier(PhonePressFeedback(pressed: configuration.isPressed, size: size))
  }
}

struct PhoneHeaderLayout {
  let width: CGFloat
  // Leave room for the clock and a gap on each side.
  var sideWidth: CGFloat { max(0, (width - 144) / 2) }
  var showsClock: Bool { sideWidth >= 140 }
  var showsPercent: Bool { sideWidth >= 164 }
  var sliderWidth: CGFloat {
    min(108, max(64, sideWidth - 44 - (showsPercent ? 56 : 0)))
  }

  static func centeredTrack(_ track: CGRect, in bounds: CGRect) -> CGRect {
    track.offsetBy(dx: 0, dy: bounds.midY - track.midY)
  }
}

struct PhoneTimelineTrack: View {
  let progress: CGFloat
  let dragging: Bool

  var body: some View {
    Rectangle().fill(.white.opacity(0.42))
      .overlay(alignment: .leading) {
        Rectangle().fill(.white).frame(width: progress)
      }
      .frame(height: dragging ? 9 : 6)
      .clipShape(Capsule())
      .overlay(alignment: .leading) {
        if dragging {
          Circle().fill(.white).frame(width: 15, height: 15).offset(x: progress - 7.5)
        }
      }
  }
}

extension PlayerScreen {
  var showsPhoneControls: Bool {
    locked || visible || player.paused || dragging || keepControls || player.info == nil
  }

  @ViewBuilder var phoneControls: some View {
    if showsPhoneControls {
      GeometryReader { proxy in
        let inset = max(48, min(80, proxy.size.width * 0.088))
        let vertical = min(26, proxy.size.height * 0.06)
        ZStack {
          if !locked {
            LinearGradient(
              stops: [
                .init(color: .black.opacity(0.48), location: 0),
                .init(color: .clear, location: 0.32),
                .init(color: .clear, location: 0.57),
                .init(color: .black.opacity(0.38), location: 1),
              ], startPoint: .top, endPoint: .bottom
            ).allowsHitTesting(false)
            VStack(spacing: 0) {
              phoneHeader(PhoneHeaderLayout(width: proxy.size.width - 2 * inset))
              Spacer(minLength: 0)
              if let info = player.info {
                VStack(spacing: vertical) {
                  phoneDetails(info)
                  phoneTimeline(info)
                }
                .onGeometryChange(for: CGFloat.self) {
                  $0.size.height + 6
                } action: {
                  phoneFooterHeight = $0
                }
              }
            }.padding(.horizontal, inset).padding(.top, vertical)
            if !dragging && player.info != nil && !player.waiting && player.error.isEmpty {
              phoneTransport
            }
          }
          if locked || (!dragging && player.info != nil && player.error.isEmpty) {
            screenLock
              .padding(.leading, inset)
              .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
          }
        }
      }
      .buttonStyle(PhonePlayerButtonStyle()).labelStyle(.iconOnly).tint(.white).foregroundStyle(.white)
      .font(.system(size: 19, weight: .medium))
      .transition(.opacity)
    }
  }

  private func phoneHeader(_ layout: PhoneHeaderLayout) -> some View {
    HStack(spacing: 8) {
      Button("关闭", systemImage: "xmark") { dismiss() }
        .frame(width: 44, height: 44).playerGlass()
      HStack(spacing: 0) {
        Button(
          picture.fill ? "适应屏幕" : "填充屏幕",
          systemImage: picture.fill ? "rectangle.inset.filled" : "rectangle"
        ) {
          picture.fill.toggle()
        }.frame(width: 44, height: 44)
        Button("画中画", systemImage: "pip.enter") { player.toggleWindow() }
          .frame(width: 44, height: 44)
          #if os(iOS)
            .disabled(
              player.floating == nil
                || !AVPictureInPictureController.isPictureInPictureSupported())
          #endif
      }.playerGlass()
      Spacer(minLength: 0)
      #if os(iOS)
        PhoneOutputVolume(model: player, layout: layout, interaction: $interaction).playerGlass()
      #endif
    }.overlay {
      if layout.showsClock, let info = player.info {
        playbackClock(info)
      }
    }
  }

  func playbackClock(_ info: SessionInfo) -> some View {
    TimelineView(.everyMinute) { clock in
      VStack(spacing: 2) {
        Text(clock.date, style: .time)
        if !player.paused && info.duration > player.current {
          let end = clock.date.addingTimeInterval(
            (info.duration - player.current) / max(0.1, player.actualSpeed))
          Text("预计 \(end.formatted(date: .omitted, time: .shortened)) 结束")
        }
      }.font(.caption.monospacedDigit()).shadow(radius: 2)
    }
    .frame(width: 128).lineLimit(1).minimumScaleFactor(0.75).allowsHitTesting(false)
  }

  private var phoneTransport: some View {
    HStack(spacing: 32) {
      let previous = neighbor(-1)
      let next = neighbor(1)
      Button("上一集", systemImage: "backward.end.fill") {
        if let previous { select(previous) }
      }.buttonStyle(PhonePlayerButtonStyle(size: 48)).disabled(previous == nil)
      Button(player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill") {
        visible = true
        interaction = Date()
        player.pause(!player.paused)
      }.font(.system(size: 36, weight: .semibold))
        .buttonStyle(PhonePlayerButtonStyle(size: 64))
      Button("下一集", systemImage: "forward.end.fill") {
        if let next { select(next) }
      }.buttonStyle(PhonePlayerButtonStyle(size: 48)).disabled(next == nil)
    }.shadow(color: .black.opacity(0.4), radius: 4, y: 1)
  }

  private func phoneDetails(_ info: SessionInfo) -> some View {
    HStack(alignment: .bottom, spacing: 16) {
      VStack(alignment: .leading, spacing: 5) {
        if !clip.episode.isEmpty {
          let season = clip.season.isEmpty ? "" : "第 \(clip.season) 季"
          Text(
            [season, "第 \(clip.episode) 集", clip.detail("episodeTitle")]
              .filter { !$0.isEmpty }.joined(separator: " · ")
          )
          .font(.system(size: 12, weight: .semibold))
        }
        Text(clip.series.isEmpty ? clip.title : clip.series)
          .font(.system(size: 19, weight: .bold))
      }.lineLimit(1).shadow(color: .black.opacity(0.55), radius: 3, y: 1)
      Spacer(minLength: 0)
      HStack(spacing: 0) {
        if episodes.count > 1 {
          Button("选集", systemImage: "list.bullet") { choosingEpisode = true }.frame(
            width: 44, height: 44)
        }
        phonePanel(info)
        #if os(iOS)
          PhoneRouteControl(presenting: $choosingRoute, interaction: $interaction)
        #endif
      }.playerGlass()
    }
  }

  private func phoneTimeline(_ info: SessionInfo) -> some View {
    let duration = max(1, info.duration)
    let position = min(duration, max(0, scrub.position(current: player.current)))
    // Keep the track below bottom-aligned subtitles rendered into the video.
    return HStack(spacing: 12) {
      Text(Self.playbackTime(position)).fixedSize()
      GeometryReader { proxy in
        let width = proxy.size.width
        let progress = width * (position / duration)
        PhoneTimelineTrack(progress: progress, dragging: dragging)
          .frame(height: 44).contentShape(Rectangle())
          .gesture(
            DragGesture(minimumDistance: 0)
              .onChanged { value in
                scrub.move(
                  to: PlayerScrub.seconds(at: value.location.x, width: width, duration: duration))
              }
              .onEnded { _ in
                if let target = scrub.edit(false, current: player.current) { player.seek(target) }
                interaction = Date()
              })
      }.frame(height: 44)
        .accessibilityElement(children: .ignore).accessibilityLabel("播放进度")
        .accessibilityValue(Self.playbackTime(position))
        .accessibilityAdjustableAction { direction in
          player.seek(position + Double(direction == .increment ? skip : -(rewind ?? skip)))
          interaction = Date()
        }
      Text("−" + Self.playbackTime(duration - position)).fixedSize()
    }.font(.system(size: 13, weight: .medium).monospacedDigit())
      .task(id: dragging ? Int(scrub.target) : -1) {
        if let file = player.offline?.file {
          guard dragging else { return }
          do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
          let frame = await LocalPreview.shared.frame(file, at: scrub.target)
          guard !Task.isCancelled, dragging else { return }
          scrub.localFrame = frame
        } else if let url = await scrub.previewURL(client: client, info: info), !Task.isCancelled {
          scrub.preview = url
        }
      }
  }

  private func panelRow(_ title: String, icon: String) -> some View {
    Label(title, systemImage: icon)
      .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
      .contentShape(Rectangle())
  }

  func phonePanel(_ info: SessionInfo) -> some View {
    Button {
      playbackMenuOpen = true
    } label: {
      Image(systemName: "gearshape.fill").frame(width: 44, height: 44)
        .contentShape(Rectangle()).accessibilityLabel("播放控制")
    }
    .popover(isPresented: $playbackMenuOpen) {
      VStack(alignment: .leading, spacing: 0) {
        Menu {
          speedMenu
        } label: {
          panelRow("播放速度", icon: "speedometer")
        }
        Divider()
        Menu {
          ForEach([15, 30, 45, 60], id: \.self) { minutes in
            Button("\(minutes) 分钟") { sleep = Date().addingTimeInterval(Double(minutes * 60)) }
          }
          if sleep != nil { Button("取消定时") { sleep = nil } }
        } label: {
          panelRow(
            sleep.map { "退出于 " + $0.formatted(date: .omitted, time: .shortened) } ?? "定时关闭",
            icon: "timer")
        }
        if player.hasDiscOptions {
          Divider()
          Button {
            playbackMenuOpen = false
            settings = true
          } label: {
            panelRow("原盘选项", icon: "opticaldisc")
          }
        }
      }
      .buttonStyle(.borderless).labelStyle(.titleAndIcon)
      .font(.body).foregroundStyle(.primary).tint(.primary)
      .frame(width: 200).padding(12)
      .presentationCompactAdaptation(.popover)
    }
  }
}

extension View {
  @ViewBuilder func playerGlass<S: Shape>(in shape: S = Capsule()) -> some View {
    glassEffect(.regular, in: shape).environment(\.colorScheme, .dark)
  }
}

#if os(iOS)
  private struct PhoneRouteControl: View {
    @Binding var presenting: Bool
    @Binding var interaction: Date
    @State private var touching = false

    var body: some View {
      PlayerRoutePicker { active in
        presenting = active
        interaction = Date()
      } touch: { down in
        touching = down
        interaction = Date()
      }
      .frame(width: 44, height: 44)
      .modifier(PhonePressFeedback(pressed: touching))
    }
  }

  private struct PlayerRoutePicker: UIViewRepresentable {
    let changed: (Bool) -> Void
    let touch: (Bool) -> Void

    @MainActor final class Coordinator: NSObject, @preconcurrency AVRoutePickerViewDelegate,
      UIGestureRecognizerDelegate
    {
      var changed: (Bool) -> Void
      var touch: (Bool) -> Void

      init(_ picker: PlayerRoutePicker) {
        changed = picker.changed
        touch = picker.touch
      }

      // Observe the native picker without intercepting its button's touch-up.
      @objc func track(_ gesture: UILongPressGestureRecognizer) {
        guard let view = gesture.view else { return }
        let inside = view.bounds.contains(gesture.location(in: view))
        switch gesture.state {
        case .began, .changed: touch(inside)
        default: touch(false)
        }
      }

      func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
      ) -> Bool { true }

      func routePickerViewWillBeginPresentingRoutes(_ routePickerView: AVRoutePickerView) {
        changed(true)
      }
      func routePickerViewDidEndPresentingRoutes(_ routePickerView: AVRoutePickerView) {
        changed(false)
      }
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> AVRoutePickerView {
      let picker = AVRoutePickerView()
      let observer = UILongPressGestureRecognizer(
        target: context.coordinator, action: #selector(Coordinator.track(_:)))
      observer.minimumPressDuration = 0
      observer.cancelsTouchesInView = false
      observer.delaysTouchesEnded = false
      observer.delegate = context.coordinator
      picker.addGestureRecognizer(observer)
      picker.delegate = context.coordinator
      picker.prioritizesVideoDevices = true
      picker.tintColor = .white
      picker.activeTintColor = .systemBlue
      return picker
    }

    func updateUIView(_ view: AVRoutePickerView, context: Context) {
      context.coordinator.changed = changed
      context.coordinator.touch = touch
    }
  }
#endif

#if os(iOS)
  private struct PhoneOutputVolume: View {
    let model: PlayerModel
    let layout: PhoneHeaderLayout
    @Binding var interaction: Date
    @State private var muted = false
    @State private var level = AVAudioSession.sharedInstance().outputVolume

    var body: some View {
      HStack(spacing: 0) {
        if layout.showsPercent {
          Text(level.formatted(.percent.precision(.fractionLength(0))))
            .font(.system(size: 16).monospacedDigit()).frame(width: 56)
        }
        SystemVolumeSlider().frame(width: layout.sliderWidth, height: 44)
        Button(
          muted ? "取消播放器静音" : "播放器静音",
          systemImage: muted || level == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill"
        ) {
          model.native.isMuted.toggle()
          interaction = Date()
        }.frame(width: 44, height: 44).disabled(model.audio == "no")
      }
      .onReceive(model.native.publisher(for: \.isMuted)) { muted = $0 }
      .onChange(of: level) { _, _ in interaction = Date() }
      .onReceive(AVAudioSession.sharedInstance().publisher(for: \.outputVolume)) { level = $0 }
    }
  }

  private final class CenteredVolumeView: MPVolumeView {
    override func volumeSliderRect(forBounds bounds: CGRect) -> CGRect {
      PhoneHeaderLayout.centeredTrack(super.volumeSliderRect(forBounds: bounds), in: bounds)
    }
  }

  private struct SystemVolumeSlider: UIViewRepresentable {
    func makeUIView(context: Context) -> MPVolumeView {
      let slider = CenteredVolumeView()
      slider.tintColor = .white
      // Keep the system volume gesture and show only the filled track.
      let clearThumb = UIGraphicsImageRenderer(size: CGSize(width: 1, height: 1)).image { _ in }
      slider.setVolumeThumbImage(clearThumb, for: .normal)
      slider.setVolumeThumbImage(clearThumb, for: .highlighted)
      return slider
    }

    func updateUIView(_ uiView: MPVolumeView, context: Context) {}
  }
#endif
