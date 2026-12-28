import MyMediaUI
import SwiftUI

#if os(iOS)
  import AVKit
#endif

func routeControlPressed(active: Bool, location: CGPoint, bounds: CGRect) -> Bool {
  active && bounds.contains(location)
}

#if os(iOS)
  struct PhoneRouteControl: View {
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

  struct PlayerRoutePicker: UIViewRepresentable {
    let changed: (Bool) -> Void
    let touch: (Bool) -> Void

    @MainActor
    final class Coordinator: NSObject, @preconcurrency AVRoutePickerViewDelegate,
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
        touch(
          routeControlPressed(
            active: gesture.state == .began || gesture.state == .changed,
            location: gesture.location(in: view), bounds: view.bounds))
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
