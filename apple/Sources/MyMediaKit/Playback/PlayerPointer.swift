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
        self?.update(
          window: event.window, point: event.locationInWindow,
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
            PointerRegion(
              pointer: pointer, changed: { hovering = $0 },
              clicked: {
                if enabled { pulse += 1 }
              }
            ).allowsHitTesting(false)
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
#endif
