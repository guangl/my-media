import SwiftUI

package enum MediaPalette {
  package static let background = Color(red: 0.043, green: 0.059, blue: 0.078)
  // The Web controls use the same blue pair (#86B5FF on dark, #245BD4 on light).
  package static let accent = Color(red: 134 / 255, green: 181 / 255, blue: 1)
  #if os(macOS)
    package static let inset: CGFloat = 36
  #else
    package static let inset: CGFloat = 20
  #endif
  package static func surface(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? background : Color(red: 0.976, green: 0.976, blue: 0.985)
  }
  static func card(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? Color(red: 0.118, green: 0.141, blue: 0.176) : .white
  }

  package static func tint(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? accent : Color(red: 36 / 255, green: 91 / 255, blue: 212 / 255)
  }

  package static func fill(_ rgb: [Double]?, scheme: ColorScheme) -> Color {
    guard let rgb, rgb.count == 3 else { return tint(scheme) }
    return Color(red: rgb[0], green: rgb[1], blue: rgb[2])
  }

  // A custom fill can match the page background. Use the default tint for bare text in that case.
  package static func link(_ rgb: [Double]?, scheme: ColorScheme) -> Color {
    let foreground: Color = scheme == .dark ? .white : .black
    return ink(for: rgb, scheme: scheme) == foreground ? tint(scheme) : fill(rgb, scheme: scheme)
  }

  package static func ink(for rgb: [Double]?, scheme: ColorScheme) -> Color {
    guard let rgb, rgb.count == 3 else { return scheme == .dark ? .black : .white }
    let linear = rgb.map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
    let luminance = linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722
    return luminance > 0.179 ? .black : .white
  }
}

extension EnvironmentValues {
  @Entry package var mediaTint: [Double]?
}

extension View {
  package func mediaCard() -> some View {
    modifier(MediaCard())
  }

  package func mediaSectionTitle() -> some View {
    font(.headline).accessibilityAddTraits(.isHeader)
  }

  #if os(macOS)
    package func mediaPanelSize(_ width: CGFloat, _ height: CGFloat, minimum: CGFloat = 380)
      -> some View
    {
      frame(
        minWidth: minimum, idealWidth: width, maxWidth: .infinity,
        minHeight: min(height, 320), idealHeight: height, maxHeight: .infinity)
    }
  #endif
}

private struct MediaCard: ViewModifier {
  @Environment(\.colorScheme) private var scheme
  func body(content: Content) -> some View {
    content.padding(MediaMetrics.inset)
      .background(MediaPalette.card(scheme), in: .rect(cornerRadius: MediaMetrics.radius))
  }
}

package struct MediaLoading: View {
  let title: String?
  package init(_ title: String? = nil) { self.title = title }

  package var body: some View {
    if let title {
      ProgressView { Text(title).font(.callout).multilineTextAlignment(.center) }
    } else {
      ProgressView().accessibilityLabel("正在加载")
    }
  }
}

package struct MediaEmptyState<Actions: View>: View {
  let title: String
  let icon: String
  let detail: Text?
  let actions: Actions

  package init(
    _ title: String, systemImage: String, description: Text? = nil,
    @ViewBuilder actions: () -> Actions = { EmptyView() }
  ) {
    self.title = title
    icon = systemImage
    detail = description
    self.actions = actions()
  }

  package var body: some View {
    ContentUnavailableView {
      Label(title, systemImage: icon)
    } description: {
      detail?.multilineTextAlignment(.center)
    } actions: {
      actions.buttonStyle(MediaButtonStyle(.primary))
    }.frame(maxWidth: .infinity, alignment: .center)
  }
}

package struct MediaFavoritesEmptyState: View {
  package init() {}

  package var body: some View {
    MediaEmptyState(
      "暂无收藏", systemImage: "heart",
      description: Text("在影片或演职员详情页点爱心，即可添加到这里。"))
  }
}

package struct MediaProgress: View {
  let value: Double
  static func clamped(_ fraction: Double) -> Double {
    fraction.isFinite ? min(1, max(0, fraction)) : 0
  }
  let overlay: Bool
  let label: String

  package init(_ fraction: Double, label: String = "观看进度", overlay: Bool = false) {
    self.label = label
    value = Self.clamped(fraction)
    self.overlay = overlay
  }

  package var body: some View {
    Group {
      if overlay {
        GeometryReader { proxy in
          Rectangle().fill(MediaPalette.accent).frame(width: proxy.size.width * value)
        }.frame(height: 4).background(.white.opacity(0.28))
      } else {
        ProgressView(value: value)
      }
    }.accessibilityElement(children: .ignore)
      .accessibilityLabel(label).accessibilityValue(value.formatted(.percent))
  }
}

package struct MediaChoice: View {
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  let title: String
  let selected: Bool

  package init(title: String, selected: Bool) {
    self.title = title
    self.selected = selected
  }

  package var body: some View {
    Text(title).font(.subheadline.weight(selected ? .semibold : .regular))
      .lineLimit(1).fixedSize().padding(.horizontal, MediaMetrics.inset).padding(.vertical, 9)
      .foregroundStyle(selected ? MediaPalette.ink(for: custom, scheme: scheme) : .primary)
      .background(
        selected ? MediaPalette.fill(custom, scheme: scheme) : Color.primary.opacity(0.08),
        in: Capsule()
      )
      .frame(minHeight: 44).contentShape(Rectangle())
      .accessibilityAddTraits(selected ? .isSelected : [])
  }
}

package struct MediaLinkLabel: View {
  let title: String
  let icon: String
  let value: String
  let chevron: Bool
  package init(_ title: String, icon: String, value: String, chevron: Bool = false) {
    self.title = title
    self.icon = icon
    self.value = value
    self.chevron = chevron
  }

  package var body: some View {
    HStack(spacing: MediaMetrics.gap) {
      Image(systemName: icon).frame(width: 24).foregroundStyle(.tint).accessibilityHidden(true)
      let label = Text(title).font(chevron ? .headline : .body).foregroundStyle(.primary)
      if value.isEmpty {
        label
        Spacer(minLength: 0)
      } else {
        let detail = Text(value).font(.subheadline).foregroundStyle(.secondary)
        ViewThatFits(in: .horizontal) {
          HStack(spacing: 8) {
            label.fixedSize()
            Spacer(minLength: 0)
            detail.fixedSize()
          }
          VStack(alignment: .leading, spacing: 4) {
            label
            detail.lineLimit(2).truncationMode(.middle)
          }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 4)
        }
      }
      if chevron {
        Image(systemName: "chevron.right").font(.caption).foregroundStyle(.secondary)
          .accessibilityHidden(true)
      }
    }.frame(minHeight: MediaMetrics.height).contentShape(Rectangle())
  }
}

package struct MediaInlineState: View {
  let message: String
  let symbol: String
  let warning: Bool
  package init(_ message: String, icon: String = "tray", warning: Bool = false) {
    self.warning = warning
    self.message = message
    symbol = icon
  }

  package var body: some View {
    Label(message, systemImage: symbol)
      .font(.callout).foregroundStyle(warning ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
      .fixedSize(horizontal: false, vertical: true)
      .padding(.vertical, 4)
  }
}

package struct MediaRetry: View {
  let title: String
  let action: () -> Void
  package init(_ title: String = "重试", action: @escaping () -> Void) {
    self.title = title
    self.action = action
  }

  package var body: some View {
    Button(title, systemImage: "arrow.clockwise", action: action)
      .buttonStyle(MediaButtonStyle(.inline))
  }
}

package struct MediaPager: View {
  @Binding var offset: Int
  let more: Bool
  let pageSize: Int
  package init(offset: Binding<Int>, more: Bool, pageSize: Int) {
    self._offset = offset
    self.more = more
    self.pageSize = max(1, pageSize)
  }

  package var body: some View {
    if offset > 0 || more {
      HStack {
        Button("上一页") { offset = max(0, offset - pageSize) }.disabled(offset <= 0)
        Spacer()
        Text("第 \(offset / pageSize + 1) 页").monospacedDigit().foregroundStyle(.secondary)
        Spacer()
        Button("下一页") { offset += pageSize }.disabled(!more)
      }.buttonStyle(MediaButtonStyle(.inline))
    }
  }
}

extension View {
  package func mediaFieldSurface(focused: Bool = false, radius: CGFloat = 9) -> some View {
    let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
    return background(.primary.opacity(0.065), in: shape)
      .overlay {
        shape.strokeBorder(.tint.opacity(focused ? 0.8 : 0)).allowsHitTesting(false)
      }
  }

  package func mediaNotice() -> some View {
    padding(.horizontal, MediaMetrics.inset).padding(.vertical, 6)
      .background(.regularMaterial, in: Capsule())
      .buttonStyle(MediaButtonStyle(.inline))
  }
}

// Also used by WidgetKit, where interactive controls must retain their AppIntent.
public struct MediaMeter: View {
  private let fraction: Double
  private let accent: Color
  private let ring: Bool

  public init(_ value: Double, accent: Color, ring: Bool = false) {
    self.fraction = MediaProgress.clamped(value)
    self.accent = accent
    self.ring = ring
  }

  public var body: some View {
    if ring {
      Circle().stroke(accent.opacity(0.25), lineWidth: 2)
        .overlay {
          Circle().trim(from: 0, to: fraction)
            .stroke(accent, style: StrokeStyle(lineWidth: 2, lineCap: .round))
            .rotationEffect(.degrees(-90))
        }
    } else {
      GeometryReader { track in
        Capsule().fill(accent.opacity(0.18))
          .overlay(alignment: .leading) {
            Capsule().fill(
              LinearGradient(
                colors: [accent.opacity(0.65), accent], startPoint: .leading, endPoint: .trailing)
            ).frame(width: track.size.width * fraction)
          }
      }.frame(height: 5)
    }
  }
}
