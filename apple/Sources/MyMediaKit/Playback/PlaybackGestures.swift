import SwiftUI

struct PlaybackGestures: ViewModifier {
  let model: PlayerModel
  let locked: Bool
  let seconds: Int
  @Binding var volume: Double
  @Binding var dimming: Double
  @Binding var visible: Bool
  @Binding var interaction: Date
  @GestureState private var holding = false
  @State private var adjustment = PlaybackDrag()

  func body(content: Content) -> some View {
    content.overlay { Color.black.opacity(dimming).allowsHitTesting(false) }
      .overlay {
        if let destination = adjustment.destination {
          Text(clockText(destination)).padding().background(.regularMaterial, in: .capsule)
        }
      }
      .onGeometryChange(for: CGSize.self) {
        $0.size
      } action: {
        size = $0
      }
      .onTapGesture(count: 2) { point in
        if !locked {
          model.seek(model.current + Double(seconds) * (point.x < size.width / 2 ? -1 : 1))
        }
      }
      .onTapGesture {
        guard !locked else { return }
        interaction = Date()
        visible.toggle()
      }
      .simultaneousGesture(drag)
      .task(id: holding) {
        guard holding && !locked else {
          if model.temporary { model.setRate(model.speed) }
          return
        }
        do { try await Task.sleep(for: .milliseconds(320)) } catch { return }
        if !model.paused { model.setRate(2, boost: true) }
      }
      #if os(macOS)
        .onAppear {
          wheel = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { event in
            guard hovering, !locked, event.window?.isKeyWindow == true else { return event }
            volume = min(1, max(0, volume + event.scrollingDeltaY / 100))
            return nil
          }
        }
        .onDisappear {
          if let wheel { NSEvent.removeMonitor(wheel) }
          wheel = nil
        }
        .onHover { hovering = $0 }
        .onContinuousHover { state in
          if case .active = state, !locked {
            visible = true
            interaction = Date()
          }
        }
      #endif
  }

  #if os(macOS)
    @State private var wheel: Any?
    @State private var hovering = false
  #endif
  @State private var size = CGSize.zero
  private var drag: some Gesture {
    DragGesture(minimumDistance: 0)
      .updating($holding) { value, state, _ in
        state = abs(value.translation.width) + abs(value.translation.height) < 12
      }
      .onChanged { value in
        guard !locked, let info = model.info else { return }
        adjustment.update(
          .init(translation: value.translation, startX: value.startLocation.x, size: size),
          current: model.current, duration: info.duration, volume: &volume, dimming: &dimming)
      }
      .onEnded { _ in
        if let destination = adjustment.destination, !locked { model.seek(destination) }
        adjustment = PlaybackDrag()
      }
  }
}

struct PlaybackDrag {
  private var original: Double?
  private(set) var destination: Double?

  struct Input {
    let translation: CGSize
    let startX: CGFloat
    let size: CGSize
  }

  mutating func update(
    _ input: Input, current: Double, duration: Double,
    volume: inout Double, dimming: inout Double
  ) {
    let delta = input.translation
    let size = input.size
    guard abs(delta.width) + abs(delta.height) >= 12 else { return }
    if abs(delta.width) > abs(delta.height) {
      let offset = delta.width / max(1, size.width) * min(180, duration)
      destination = max(0, min(duration, current + offset))
    } else if destination == nil {
      let left = input.startX < size.width / 2
      if original == nil { original = left ? dimming : volume }
      let amount = delta.height / max(1, size.height)
      if left {
        dimming = max(0, min(0.85, (original ?? 0) + amount))
      } else {
        volume = max(0, min(1, (original ?? 1) - amount))
      }
    }
  }
}
