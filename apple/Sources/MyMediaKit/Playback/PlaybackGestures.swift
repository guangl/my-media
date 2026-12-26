import MyMediaUI
import SwiftUI

#if os(macOS)
  import AppKit
#endif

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

struct PlaybackIndicator: View {
  let symbol: String
  let text: String
  var progress: Double?

  var body: some View {
    HStack(spacing: 7) {
      Image(systemName: symbol).font(.system(size: 12, weight: .bold))
      if let progress {
        MediaMeter(progress, accent: .white).accessibilityHidden(true).frame(width: 82)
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
  var fullscreenAction: (() -> Void)?
  var muteAction: (() -> Void)?
  var fillAction: ((Bool) -> Void)?
  var closeAction: (() -> Void)?
  @State private var movingWindow = false
  @State private var horizontal = 0.0
  @State private var pinching = false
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
            + PlayerScreen.playbackTime(info.duration) + "  "
            + (destination >= model.current ? "+" : "−")
            + PlayerScreen.playbackTime(abs(destination - model.current)))
      } else if let left = adjustment.adjustingBrightness {
        let level = left ? 1 - dimming : volume
        VStack {
          Image(systemName: left ? "sun.max.fill" : "speaker.wave.2.fill")
          Capsule().fill(.white.opacity(0.25)).frame(width: 6, height: 92)
            .overlay(alignment: .bottom) {
              Capsule().fill(.white).frame(width: 6, height: 92 * level)
            }
          Text(level.formatted(.percent.precision(.fractionLength(0)))).font(
            .caption.monospacedDigit())
        }.padding(12).playerGlass().foregroundStyle(.white)
          .padding(.horizontal, 68).frame(
            maxWidth: .infinity, alignment: left ? .leading : .trailing)
      }
    }.padding(.top, 22).allowsHitTesting(false)
  }

  func body(content: Content) -> some View {
    content
      #if os(iOS)
        .background {
          VolumeHost(levels: levels).frame(width: 120, height: 32)
          .allowsHitTesting(false).accessibilityHidden(true)
        }
        .onDisappear { levels.restoreBrightness() }
        .sensoryFeedback(.impact(weight: .light), trigger: adjustment.active) { _, active in active
        }
        .sensoryFeedback(.selection, trigger: atBoundary) { _, active in active }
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
      #if os(iOS)
        .simultaneousGesture(zoom)
        .background { TwoFingerTap { if !locked { model.pause(!model.paused) } } }
      #endif
      .gesture(taps)
      .simultaneousGesture(drag)
      .onChange(of: touching) { _, active in
        // Cancelled gestures skip onEnded. Discard the preview without seeking.
        if !active {
          adjustment = PlaybackDrag()
          movingWindow = false
        }
      }
      .task(id: holding && !locked && !pinching) {
        await updateHold(holding && !locked && !pinching)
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
        .onContinuousHover(perform: revealControls)
      #endif
  }

  #if os(macOS)
    private func revealControls(_ state: HoverPhase) {
      if case .active = state, model.scanDirection == 0, !model.temporary {
        let now = Date()
        guard !visible || now.timeIntervalSince(interaction) >= 0.25 else { return }
        visible = true
        interaction = now
      }
    }
  #endif

  private var zoom: some Gesture {
    MagnifyGesture().onChanged { _ in
      pinching = true
      adjustment = PlaybackDrag()
    }.onEnded { gesture in
      if !locked { fillAction?(gesture.magnification > 1) }
      pinching = false
    }
  }

  private var taps: some Gesture {
    SpatialTapGesture(count: 2).exclusively(before: SpatialTapGesture())
      .onEnded { tap in
        switch tap {
        case .first(let point): doubleTap(at: point.location.x, width: size.width)
        case .second:
          #if os(macOS)
            if !locked {
              model.pause(!model.paused)
              visible = model.paused
              interaction = Date()
            }
          #else
            toggleVisibility()
          #endif
        }
      }
  }

  func doubleTap(at position: CGFloat, width: CGFloat) {
    guard !locked, width > 0 else { return }
    interaction = Date()
    #if os(macOS)
      if let fullscreenAction {
        fullscreenAction()
        return
      }
    #endif
    model.pause(!model.paused)
    visible = model.paused
  }

  private var atBoundary: Bool {
    if let left = adjustment.adjustingBrightness {
      let value = left ? dimming : volume
      return value <= 0 || value >= 1
    }
    if let target = adjustment.destination { return target == 0 || target == model.info?.duration }
    return false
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
    guard !model.paused, model.info != nil else { return }
    do { try await Task.sleep(for: .milliseconds(260)) } catch { return }
    guard !model.paused, !model.ended, !model.finished, model.error.isEmpty,
      !pinching, !movingWindow, !adjustment.active, !Task.isCancelled
    else { return }
    visible = false
    let rate = PlaybackDrag.holdSpeed(
      current: model.speed, preferred: UserDefaults.standard.double(forKey: "holdRate"))
    model.boostRate = rate
    model.setRate(rate, boost: true)
  }

  #if os(macOS)
    private func installWheel() {
      controlsLocked = locked
      wheel = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .otherMouseDown]) { event in
        guard hovering, !controlsLocked, event.window?.isKeyWindow == true else { return event }
        if event.type == .otherMouseDown {
          guard event.buttonNumber == 2 else { return event }
          muteAction?()
          return nil
        }
        guard event.momentumPhase.isEmpty else { return nil }
        if abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY) {
          if event.phase == .began { horizontal = 0 }
          horizontal += event.scrollingDeltaX
          if abs(horizontal) >= 5 {
            model.jumpTo(model.current + horizontal / 5)
            horizontal = 0
          }
        } else if event.scrollingDeltaY != 0 {
          volume = min(1, max(0, volume + event.scrollingDeltaY / 100))
        }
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

}

extension PlaybackGestures {
  private var drag: some Gesture {
    DragGesture(minimumDistance: 0)
      .updating($touching) { _, state, _ in state = true }
      .updating($holding) { value, state, _ in
        state = model.temporary || PlaybackDrag.canHold(translation: value.translation)
      }
      .onChanged { value in
        guard !locked, !pinching, let info = model.info else { return }
        #if os(macOS)
          if fullscreenAction != nil {
            if !movingWindow, !model.temporary,
              !PlaybackDrag.canHold(translation: value.translation),
              let event = NSApp.currentEvent,
              event.type == .leftMouseDragged, let window = event.window,
              !window.styleMask.contains(.fullScreen)
            {
              movingWindow = true
              window.performDrag(with: event)
            }
            return
          }
        #else
          guard value.startLocation.x > 18, value.startLocation.x < size.width - 18,
            value.startLocation.y > 18, value.startLocation.y < size.height - 18
          else { return }
          guard !model.temporary else { return }
          if PlaybackDrag.canDismiss(from: value.startLocation, in: size),
            value.translation.height > abs(value.translation.width)
          {
            return
          }
        #endif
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
      .onEnded { value in
        #if os(iOS)
          if !locked && !model.temporary && !pinching && !adjustment.active,
            PlaybackDrag.canDismiss(from: value.startLocation, in: size),
            value.translation.height > max(80, abs(value.translation.width))
          {
            closeAction?()
          }
        #endif
        if let destination = adjustment.destination, !locked { model.jumpTo(destination) }
        adjustment = PlaybackDrag()
      }
  }
}

#if os(iOS)
  private struct TwoFingerTap: UIViewRepresentable {
    let action: () -> Void
    final class Anchor: UIView {
      var action: (() -> Void)?
      lazy var tap = UITapGestureRecognizer(target: self, action: #selector(fire))
      @objc func fire() {
        guard bounds.contains(tap.location(in: self)), window?.isKeyWindow == true else { return }
        action?()
      }
      override func didMoveToWindow() {
        super.didMoveToWindow()
        tap.view?.removeGestureRecognizer(tap)
        tap.numberOfTouchesRequired = 2
        tap.cancelsTouchesInView = false
        window?.addGestureRecognizer(tap)
      }
    }
    func makeUIView(context: Context) -> Anchor { Anchor() }
    func updateUIView(_ view: Anchor, context: Context) { view.action = action }
    static func dismantleUIView(_ view: Anchor, coordinator: ()) {
      view.tap.view?.removeGestureRecognizer(view.tap)
    }
  }
#endif
