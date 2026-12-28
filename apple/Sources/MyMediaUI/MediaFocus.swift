import SwiftUI

/// A label with its own indicator (a radio dot, checkbox or switch) draws focus there.
enum MediaFocusMark {
  case indicator
  case outline(radius: CGFloat, inset: CGFloat = 0)
  case underline
  case player
}

extension View {
  /// Applied to the actual focus target. Disabling the effect on a button's label
  /// alone leaves the rectangular system ring around the button.
  @ViewBuilder func mediaKeyboardFocus(_ mark: MediaFocusMark) -> some View {
    #if os(macOS)
      modifier(MediaControlFocus(mark: mark))
    #else
      self
    #endif
  }

  @ViewBuilder func mediaIndicatorFocus(_ mark: MediaFocusMark) -> some View {
    #if os(macOS)
      overlay { MediaFocusIndicator(mark: mark) }
    #else
      self
    #endif
  }
}

#if os(macOS)
  /// Fill the space between two paths. A stroked full-radius rectangle can
  /// leave short straight caps at the four tangents on macOS.
  struct MediaFocusOutline: Shape {
    let radius: CGFloat
    let thickness: CGFloat

    func path(in rect: CGRect) -> Path {
      let limit = min(rect.width, rect.height) / 2
      let corner = min(limit, max(0, radius))
      let style: RoundedCornerStyle = corner == limit ? .circular : .continuous
      var path = Path()
      path.addRoundedRect(
        in: rect, cornerSize: CGSize(width: corner, height: corner), style: style)
      if limit > thickness {
        let inner = max(0, corner - thickness)
        path.addRoundedRect(
          in: rect.insetBy(dx: thickness, dy: thickness),
          cornerSize: CGSize(width: inner, height: inner), style: style)
      }
      return path
    }
  }

  extension EnvironmentValues {
    @Entry fileprivate var mediaControlFocused = false
  }

  private struct MediaControlFocus: ViewModifier {
    let mark: MediaFocusMark
    @FocusState private var focused: Bool
    @Environment(\.isEnabled) private var enabled

    func body(content: Content) -> some View {
      content
        .focused($focused)
        .focusEffectDisabled()
        .mediaIndicatorFocus(mark)
        .environment(\.mediaControlFocused, focused && enabled)
    }
  }

  private struct MediaFocusIndicator: View {
    let mark: MediaFocusMark
    @Environment(\.mediaControlFocused) private var focused
    @Environment(\.mediaTint) private var custom
    @Environment(\.colorScheme) private var scheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
      if focused {
        let tint = MediaPalette.link(custom, scheme: scheme)
        let width: CGFloat = contrast == .increased ? 2.5 : 1.75
        Group {
          switch mark {
          case .indicator:
            EmptyView()
          case .outline(let radius, let inset):
            MediaFocusOutline(radius: radius - inset, thickness: width)
              .fill(tint, style: FillStyle(eoFill: true))
              .padding(inset)
          case .underline:
            Capsule().fill(tint).frame(height: width)
              .frame(maxHeight: .infinity, alignment: .bottom)
              .offset(y: 2)
          case .player:
            MediaFocusOutline(radius: .infinity, thickness: width)
              .fill(.white, style: FillStyle(eoFill: true))
              .padding(1)
          }
        }
        .accessibilityHidden(true).allowsHitTesting(false)
      }
    }
  }
#endif
