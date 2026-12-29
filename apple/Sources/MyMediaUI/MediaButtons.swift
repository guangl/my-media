import SwiftUI

package enum MediaMetrics {
  #if os(macOS)
    static let inlineHeight: CGFloat = 24
    package static let height: CGFloat = 34
    static let actionHeight: CGFloat = 40
  #else
    static let inlineHeight: CGFloat = 44
    package static let height: CGFloat = 44
    static let actionHeight: CGFloat = 44
  #endif
  static let inset: CGFloat = 14
  static let radius: CGFloat = 16
  static let gap: CGFloat = 12
}

package struct MediaButtonStyle: PrimitiveButtonStyle {
  package enum Kind { case primary, secondary, icon, capsule, inline }
  private let kind: Kind

  package init(_ kind: Kind = .secondary) { self.kind = kind }

  package func makeBody(configuration: Configuration) -> some View {
    let radius: CGFloat = kind == .capsule || kind == .icon ? 100 : 11
    Button(configuration)
      .buttonStyle(MediaButtonSurface(kind: kind, radius: radius))
      .mediaKeyboardFocus(kind == .inline ? .underline : .outline(radius: radius, inset: -3))
  }
}

private struct MediaButtonSurface: ButtonStyle {
  let kind: MediaButtonStyle.Kind
  let radius: CGFloat
  @Environment(\.isEnabled) private var enabled
  @Environment(\.accessibilityReduceMotion) private var reduced
  @State private var hovered = false
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom

  func makeBody(configuration: Configuration) -> some View {
    let pressed = configuration.isPressed && enabled
    let destructive = configuration.role == .destructive
    let tint = destructive ? Color.red : MediaPalette.fill(custom, scheme: scheme)
    let ink = destructive ? Color.white : MediaPalette.ink(for: custom, scheme: scheme)
    let foreground: Color =
      switch kind {
      case .primary: ink
      case .inline: destructive ? .red : MediaPalette.link(custom, scheme: scheme)
      default: destructive ? .red : .primary
      }
    let inline = kind == .inline
    let highlight = pressed ? 0.17 : hovered && enabled ? 0.09 : 0
    let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
    Group {
      if inline {
        configuration.label
      } else if kind == .icon {
        configuration.label.labelStyle(.iconOnly)
      } else {
        configuration.label.labelStyle(.titleAndIcon)
      }
    }
    .font(inline ? .body : .callout.weight(.semibold))
    .padding(.horizontal, kind == .icon || inline ? 0 : MediaMetrics.inset)
    .frame(
      minWidth: inline ? nil : MediaMetrics.height,
      minHeight: inline ? MediaMetrics.inlineHeight : MediaMetrics.height
    )
    .foregroundStyle(foreground)
    .background(kind == .primary ? tint : tint.opacity(inline ? 0 : 0.12), in: shape)
    .overlay(shape.fill(Color.primary.opacity(highlight)).allowsHitTesting(false))
    .opacity(enabled ? 1 : 0.4)
    .scaleEffect(pressed && !reduced ? 0.96 : 1)
    .contentShape(Rectangle())
    .onHover { hovered = $0 }
    .animation(reduced ? nil : .easeOut(duration: 0.12), value: pressed)
  }
}

package struct PlayerActionLabel: View {
  #if os(macOS)
    private let minimumWidth: CGFloat = 84
  #else
    // Keep the tap target in place when a skip changes to undo.
    @ScaledMetric(relativeTo: .callout) private var minimumWidth: CGFloat = 160
  #endif

  let title: String
  let icon: String
  package init(_ title: String, icon: String) {
    self.title = title
    self.icon = icon
  }

  package var body: some View {
    Label(title, systemImage: icon)
      #if os(macOS)
        .font(.system(size: 14, weight: .semibold))
      #else
        .font(.callout.weight(.semibold))
      #endif
      .labelStyle(.titleAndIcon).foregroundStyle(.white)
      .lineLimit(1).padding(.horizontal, MediaMetrics.inset)
      .frame(minWidth: minimumWidth, minHeight: MediaMetrics.actionHeight)
      .fixedSize().playerGlass()
  }
}

package struct PlayerActionButton: View {
  let title: String
  let icon: String
  let action: () -> Void
  package init(_ title: String, icon: String, action: @escaping () -> Void) {
    self.title = title
    self.icon = icon
    self.action = action
  }

  package var body: some View {
    Button(action: action) {
      PlayerActionLabel(title, icon: icon)
    }
    #if os(macOS)
      .buttonStyle(PlayerButtonStyle())
    #else
      .buttonStyle(PhonePlayerButtonStyle())
    #endif
  }
}

package struct PlaybackActionStyle: PrimitiveButtonStyle {
  let primary: Bool
  package init(primary: Bool = false) { self.primary = primary }

  package func makeBody(configuration: Configuration) -> some View {
    Button(configuration)
      .buttonStyle(PlaybackActionSurface(primary: primary))
      .mediaKeyboardFocus(.player)
  }
}

private struct PlaybackActionSurface: ButtonStyle {
  let primary: Bool

  func makeBody(configuration: Configuration) -> some View {
    configuration.label.font(.callout.weight(.medium)).lineLimit(1)
      .padding(.horizontal, 13).frame(minHeight: MediaMetrics.actionHeight)
      .foregroundStyle(primary ? Color.black : Color.white)
      .background(.white.opacity(primary ? 1 : 0.15), in: Capsule())
      #if os(macOS)
        .modifier(PlayerButtonFeedback(pressed: configuration.isPressed, bright: primary))
      #else
        .modifier(PhonePressFeedback(pressed: configuration.isPressed))
        .opacity(configuration.isPressed && primary ? 0.75 : 1)
      #endif
  }
}

package struct MediaCardButtonStyle: PrimitiveButtonStyle {
  private let mark: MediaFocusMark
  private var labelProvidesFeedback = false
  package init(labelProvidesFeedback: Bool = false) {
    mark = .outline(radius: 10)
    self.labelProvidesFeedback = labelProvidesFeedback
  }
  init(focus: MediaFocusMark) { mark = focus }

  package func makeBody(configuration: Configuration) -> some View {
    Button(configuration)
      .buttonStyle(MediaCardPress(labelProvidesFeedback: labelProvidesFeedback))
      .mediaKeyboardFocus(mark)
  }
}

private struct MediaCardPress: ButtonStyle {
  let labelProvidesFeedback: Bool
  @Environment(\.isEnabled) private var enabled
  @Environment(\.accessibilityReduceMotion) private var reduced
  func makeBody(configuration: Configuration) -> some View {
    let label = configuration.label.contentShape(Rectangle())
    if labelProvidesFeedback {
      label
    } else {
      let down = enabled && configuration.isPressed
      label.opacity(!enabled ? 0.45 : down ? 0.78 : 1)
        .scaleEffect(down && !reduced ? 0.98 : 1)
        .animation(reduced ? nil : .easeOut(duration: 0.12), value: down)
    }
  }
}

public struct MediaPlayLabel: View {
  let title: String
  let icon: String
  let outlined: Bool

  public init(_ title: String, icon: String = "play.fill", outlined: Bool = false) {
    self.outlined = outlined
    self.title = title
    self.icon = icon
  }

  public var body: some View {
    Label(title, systemImage: icon).font(.headline)
      .lineLimit(2).minimumScaleFactor(0.75).padding(.horizontal, 12)
      .frame(maxWidth: .infinity, minHeight: 44)
      .modifier(MediaPlaySurface(outlined: outlined))
  }
}

private struct MediaPlaySurface: ViewModifier {
  let outlined: Bool
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var tint
  func body(content: Content) -> some View {
    if outlined {
      content.foregroundStyle(.primary)
        .overlay(Capsule(style: .circular).strokeBorder(.primary.opacity(0.65)))
        .contentShape(Capsule())
    } else {
      content.foregroundStyle(MediaPalette.ink(for: tint, scheme: scheme))
        .background(MediaPalette.fill(tint, scheme: scheme), in: Capsule())
        .contentShape(Capsule())
    }
  }
}

package struct CinemaCircle: View {
  package init(title: String, icon: String) {
    self.title = title
    self.icon = icon
  }
  let title: String
  let icon: String
  @State private var hovered = false
  @Environment(\.accessibilityReduceMotion) private var reduced
  package var body: some View {
    Label(title, systemImage: icon).labelStyle(.iconOnly).font(.title3.weight(.medium))
      .frame(width: 44, height: 44).background(.thinMaterial, in: Circle())
      .overlay(Circle().strokeBorder(.primary.opacity(hovered ? 0.32 : 0.08)))
      .contentShape(Circle()).onHover { hovered = $0 }
      .scaleEffect(hovered && !reduced ? 1.05 : 1)
      .animation(reduced ? nil : .easeOut(duration: 0.14), value: hovered).help(title)
  }
}

#if os(macOS)
  package struct PanelCloseButton: View {
    package init(title: String, close: @escaping () -> Void) {
      self.title = title
      self.close = close
    }
    let title: String
    let close: () -> Void

    package var body: some View {
      Button(action: close) {
        Label(title, systemImage: "xmark").labelStyle(.iconOnly)
          .font(.system(size: 12, weight: .semibold))
          .frame(width: 28, height: 28).background(.primary.opacity(0.07), in: Circle())
          .contentShape(Circle())
      }.buttonStyle(MediaCardButtonStyle(focus: .outline(radius: 14, inset: -3)))
        .keyboardShortcut(.cancelAction).help(title)
    }
  }

#endif
