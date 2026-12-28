import SwiftUI

/// Keep the state visible when an inactive Mac window dims native switch tracks.
public struct MediaSwitchStyle: ToggleStyle {
  @Environment(\.labelsVisibility) private var visibility
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom

  public init() {}

  public func makeBody(configuration: Configuration) -> some View {
    #if os(macOS)
      HStack(spacing: 10) {
        if visibility != .hidden {
          configuration.label
          Spacer(minLength: 0)
        }
        SwitchTrack(isOn: configuration.$isOn)
      }
      .accessibilityRepresentation {
        Toggle(configuration).toggleStyle(.switch)
      }
    #else
      Toggle(configuration).toggleStyle(.switch).tint(MediaPalette.fill(custom, scheme: scheme))
    #endif
  }
}

#if os(macOS)
  private struct SwitchTrack: View {
    @Binding var isOn: Bool
    @Environment(\.colorScheme) private var scheme
    @Environment(\.mediaTint) private var custom
    @Environment(\.controlSize) private var size
    @Environment(\.layoutDirection) private var direction
    @Environment(\.isEnabled) private var enabled
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.accessibilityReduceMotion) private var reduced
    @GestureState private var translation: CGFloat?
    @State private var hovered = false

    private var height: CGFloat { size == .mini || size == .small ? 18 : 22 }
    private var travel: CGFloat { height - 4 }
    private var axis: CGFloat { direction == .rightToLeft ? -1 : 1 }

    var body: some View {
      let position = min(travel, max(0, (isOn ? travel : 0) + (translation ?? 0) * axis))
      let active = position > travel / 2
      let accent = MediaPalette.link(custom, scheme: scheme)
      let track = Capsule(style: .circular)
      Button {
        isOn.toggle()
      } label: {
        ZStack(alignment: .leading) {
          track.fill(active ? accent : Color.secondary.opacity(scheme == .dark ? 0.6 : 0.48))
          if active {
            Image(systemName: "checkmark")
              .font(.system(size: height * 0.46, weight: .bold))
              .foregroundStyle(MediaPalette.ink(for: nil, scheme: scheme))
              .frame(width: travel + 2)
          }
          Circle().fill(.white)
            .overlay(Circle().strokeBorder(.black.opacity(0.1), lineWidth: 0.5))
            .shadow(color: .black.opacity(0.18), radius: 1.2, y: 0.7)
            .frame(width: travel, height: travel)
            .padding(2).offset(x: position)
        }
        .frame(width: travel + height, height: height)
        .overlay(track.strokeBorder(.primary.opacity(contrast == .increased ? 0.75 : 0.12)))
        .mediaIndicatorFocus(.outline(radius: height / 2, inset: -3))
        .shadow(color: hovered && enabled ? accent.opacity(0.24) : .clear, radius: 3)
        .frame(minHeight: height + 6).contentShape(Rectangle())
        .animation(reduced || translation != nil ? nil : .easeOut(duration: 0.15), value: position)
      }
      .buttonStyle(.plain)
      .mediaKeyboardFocus(.indicator)
      .opacity(enabled ? 1 : 0.5)
      .onHover { hovered = $0 }
      .highPriorityGesture(
        DragGesture(minimumDistance: 3)
          .updating($translation) { event, delta, _ in
            if enabled { delta = event.translation.width }
          }
          .onEnded { event in
            guard enabled, abs(event.translation.width) > abs(event.translation.height) else {
              return
            }
            isOn = (isOn ? travel : 0) + event.translation.width * axis > travel / 2
          })
    }
  }
#endif
