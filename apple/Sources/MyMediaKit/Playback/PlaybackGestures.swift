import SwiftUI

#if os(iOS)
  import AVFoundation
  import MediaPlayer
  import UIKit

  @MainActor private final class PhoneLevels {
    lazy var view = MPVolumeView()
    private var screen: UIScreen? { view.window?.windowScene?.screen }
    private var previousBrightness: (screen: UIScreen, value: CGFloat)?

    var brightness: Double { Double(screen?.brightness ?? 0.5) }
    var volume: Double { Double(AVAudioSession.sharedInstance().outputVolume) }

    func setBrightness(_ value: Double) {
      guard let screen else { return }
      if previousBrightness == nil { previousBrightness = (screen, screen.brightness) }
      screen.brightness = value
    }

    func restoreBrightness() {
      if let previousBrightness { previousBrightness.screen.brightness = previousBrightness.value }
      previousBrightness = nil
    }

    func setVolume(_ value: Double) {
      guard let slider = view.subviews.compactMap({ $0 as? UISlider }).first else { return }
      slider.setValue(Float(value), animated: false)
      slider.sendActions(for: .touchUpInside)
    }
  }

  private struct VolumeHost: UIViewRepresentable {
    let levels: PhoneLevels
    func makeUIView(context: Context) -> MPVolumeView { levels.view }
    func updateUIView(_ view: MPVolumeView, context: Context) {}
  }
#endif

extension View {
  func playbackNotice() -> some View {
    font(.system(size: 14, weight: .semibold, design: .rounded))
      .foregroundStyle(.white).monospacedDigit().lineLimit(1).minimumScaleFactor(0.8)
      .padding(.horizontal, 12).frame(minHeight: 34)
      .playerGlass().allowsHitTesting(false)
  }
}

struct PlaybackIndicator: View {
  let symbol: String
  let text: String
  var progress: Double?

  var body: some View {
    HStack(spacing: 7) {
      Image(systemName: symbol).font(.system(size: 12, weight: .bold))
      if let progress {
        ProgressView(value: progress).progressViewStyle(.linear).tint(.white).frame(width: 82)
      }
      Text(text)
    }.playbackNotice()
  }
}

struct PlaybackGestures: ViewModifier {
  let model: PlayerModel
  let locked: Bool
  let seconds: Int
  var backward: Int?
  @Binding var volume: Double
  @Binding var dimming: Double
  @Binding var visible: Bool
  @Binding var interaction: Date
  @GestureState private var touching = false
  @GestureState private var holding = false
  @State private var adjustment = PlaybackDrag()

  #if os(iOS)
    @State private var levels = PhoneLevels()
  #endif

  @ViewBuilder private var feedback: some View {
    Group {
      if let destination = adjustment.destination, let info = model.info {
        PlaybackIndicator(
          symbol: destination < model.current ? "backward.fill" : "forward.fill",
          text: PlayerScreen.playbackTime(destination) + " / "
            + PlayerScreen.playbackTime(info.duration))
      } else if let left = adjustment.adjustingBrightness {
        let level = left ? 1 - dimming : volume
        PlaybackIndicator(
          symbol: left
            ? "sun.max.fill" : (level == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill"),
          text: level.formatted(.percent.precision(.fractionLength(0))), progress: level)
      }
    }.padding(.top, visible || model.paused ? 78 : 20)
  }

  func body(content: Content) -> some View {
    content
      #if os(iOS)
        .background {
          VolumeHost(levels: levels).frame(width: 120, height: 32)
          .allowsHitTesting(false).accessibilityHidden(true)
        }
        .onDisappear { levels.restoreBrightness() }
        .sensoryFeedback(.impact(weight: .medium), trigger: model.temporary) { _, active in active }
      #else
        .overlay { Color.black.opacity(dimming).allowsHitTesting(false) }
      #endif
      .overlay(alignment: .top) { feedback }
      .onGeometryChange(for: CGSize.self) {
        $0.size
      } action: {
        size = $0
      }
      .gesture(taps)
      .simultaneousGesture(drag)
      .onChange(of: touching) { _, active in
        // Cancelled gestures skip onEnded. Discard the preview without seeking.
        if !active && adjustment.active { adjustment = PlaybackDrag() }
      }
      .task(id: holding && !locked) {
        await updateHold(holding)
      }
      .onDisappear {
        if model.temporary { model.setRate(model.speed) }
      }
      #if os(macOS)
        .onAppear(perform: installWheel)
        .onChange(of: locked) { controlsLocked = locked }
        .onDisappear {
          if let wheel { NSEvent.removeMonitor(wheel) }
          wheel = nil
        }
        .onHover { hovering = $0 }
        .onContinuousHover { state in
          if case .active = state, model.scanDirection == 0, !model.temporary {
            let now = Date()
            guard !visible || now.timeIntervalSince(interaction) >= 0.25 else { return }
            visible = true
            interaction = now
          }
        }
      #endif
  }

  private var taps: some Gesture {
    SpatialTapGesture(count: 2).exclusively(before: SpatialTapGesture())
      .onEnded { tap in
        switch tap {
        case .first(let point): doubleTap(at: point.location.x, width: size.width)
        case .second: toggleVisibility()
        }
      }
  }

  func doubleTap(at position: CGFloat, width: CGFloat) {
    guard !locked, width > 0 else { return }
    interaction = Date()
    if (width / 3...width * 2 / 3).contains(position) {
      model.pause(!model.paused)
      visible = model.paused
      return
    }
    visible = false
    model.seek(model.current + Double(position < width / 2 ? -(backward ?? seconds) : seconds))
  }

  func toggleVisibility() {
    guard !locked else { return }
    interaction = Date()
    visible.toggle()
  }

  func updateHold(_ active: Bool) async {
    guard active && !locked else {
      if model.temporary { model.setRate(model.speed) }
      return
    }
    do { try await Task.sleep(for: .milliseconds(320)) } catch { return }
    if !model.paused && !adjustment.active && !Task.isCancelled {
      visible = false
      model.setRate(2, boost: true)
    }
  }

  #if os(macOS)
    private func installWheel() {
      controlsLocked = locked
      wheel = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { event in
        guard hovering, abs(event.scrollingDeltaY) > abs(event.scrollingDeltaX), !controlsLocked,
          event.window?.isKeyWindow == true
        else { return event }
        volume = min(1, max(0, volume + event.scrollingDeltaY / 100))
        return nil
      }
    }

    @State private var controlsLocked = false
    @State private var wheel: Any?
    @State private var hovering = false
  #endif
  @State private var size = CGSize.zero
  private var maximumDimming: Double {
    #if os(iOS)
      1
    #else
      0.85
    #endif
  }

  private var drag: some Gesture {
    DragGesture(minimumDistance: 0)
      .updating($touching) { _, state, _ in state = true }
      .updating($holding) { value, state, _ in
        state = abs(value.translation.width) + abs(value.translation.height) < 12
      }
      .onChanged { value in
        guard !locked, let info = model.info else { return }
        #if os(iOS)
          if !adjustment.active {
            volume = levels.volume
            dimming = 1 - levels.brightness
          }
        #endif
        adjustment.update(
          .init(translation: value.translation, startX: value.startLocation.x, size: size),
          current: model.current, duration: info.duration, volume: &volume, dimming: &dimming,
          maximumDimming: maximumDimming)
        #if os(iOS)
          if adjustment.active { visible = false }
          if let left = adjustment.adjustingBrightness {
            if left { levels.setBrightness(1 - dimming) } else { levels.setVolume(volume) }
          }
        #endif
      }
      .onEnded { _ in
        if let destination = adjustment.destination, !locked { model.seek(destination) }
        adjustment = PlaybackDrag()
      }
  }
}
