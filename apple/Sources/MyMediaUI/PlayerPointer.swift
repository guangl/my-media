import SwiftUI

#if os(macOS)
  import AppKit

  // Read the event in window coordinates, including after a Space transition.
  // The probes never take clicks away from native menus, buttons or sliders.
  @MainActor package final class PlayerPointer {
    package init() {}
    private let regions = NSHashTable<Region>.weakObjects()
    private var monitor: Any?
    package var isOverControl: Bool { regions.allObjects.contains { $0.inside } }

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

    package func update(window: NSWindow?, point: CGPoint, down: Bool) {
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
    @Entry package var playerPointer: PlayerPointer?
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

  package struct PlayerButtonFeedback: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.isEnabled) private var enabled
    @Environment(\.playerPointer) private var pointer
    @State private var hovering = false
    @State private var pulse = 0
    package init(pressed: Bool = false, bright: Bool = false) {
      self.pressed = pressed
      self.bright = bright
    }
    var pressed = false
    var bright = false

    package func body(content: Content) -> some View {
      let active = enabled && hovering
      let down = enabled && (pressed || pulse != 0)
      content
        .contentShape(Rectangle())
        .overlay {
          Capsule()
            .fill((bright ? Color.black : .white).opacity(down ? 0.32 : active ? 0.20 : 0))
            .overlay {
              Capsule(style: .circular).strokeBorder(
                .white.opacity(active ? 0.58 : 0), lineWidth: 1.25)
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

  package struct PlayerButtonStyle: PrimitiveButtonStyle {
    private let inline: Bool

    package init(inline: Bool = false) { self.inline = inline }

    package func makeBody(configuration: Configuration) -> some View {
      Button(configuration)
        .buttonStyle(PlayerButtonSurface(inline: inline))
        .mediaKeyboardFocus(inline ? .underline : .player)
    }
  }

  private struct PlayerButtonSurface: ButtonStyle {
    let inline: Bool

    func makeBody(configuration: Configuration) -> some View {
      configuration.label
        .padding(.horizontal, inline ? 5 : 0)
        .frame(minHeight: inline ? 22 : nil)
        .modifier(PlayerButtonFeedback(pressed: configuration.isPressed))
    }
  }

  package struct TransportStyle: PrimitiveButtonStyle {
    package init(primary: Bool = false) { self.primary = primary }
    let primary: Bool

    package func makeBody(configuration: Configuration) -> some View {
      Button(configuration)
        .buttonStyle(TransportSurface(primary: primary)).mediaKeyboardFocus(.player)
    }
  }

  private struct TransportSurface: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    let primary: Bool

    func makeBody(configuration: Configuration) -> some View {
      configuration.label
        .frame(width: primary ? 40 : 34, height: primary ? 40 : 34)
        .foregroundStyle(primary ? Color.black : Color.white)
        .background(.white.opacity(primary ? 0.96 : 0), in: Circle())
        .opacity(enabled ? 1 : 0.36)
        .modifier(PlayerButtonFeedback(pressed: configuration.isPressed, bright: primary))
    }
  }

#endif
