import SwiftUI

package enum MediaNoticeKind: String, CaseIterable {
  case info = "提示"
  case success = "成功"
  case warning = "警告"
  case error = "错误"

  var symbol: String {
    switch self {
    case .info: "info.circle.fill"
    case .success: "checkmark.circle.fill"
    case .warning: "exclamationmark.triangle.fill"
    case .error: "xmark.octagon.fill"
    }
  }

  func color(_ custom: [Double]?, scheme: ColorScheme) -> Color {
    switch self {
    case .info, .success: return MediaPalette.link(custom, scheme: scheme)
    case .warning:
      return scheme == .dark
        ? Color(red: 1, green: 0.7, blue: 0.34) : Color(red: 0.69, green: 0.34, blue: 0.02)
    case .error:
      return scheme == .dark
        ? Color(red: 1, green: 0.48, blue: 0.46) : Color(red: 0.78, green: 0.18, blue: 0.18)
    }
  }
}

/// Inline feedback with a separate, optional action such as MediaRetry.
package struct MediaNotice<Action: View>: View {
  private let message: String
  private let kind: MediaNoticeKind
  private let action: Action
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom

  package init(
    _ message: String, _ kind: MediaNoticeKind = .info,
    @ViewBuilder action: () -> Action = { EmptyView() }
  ) {
    self.message = message
    self.kind = kind
    self.action = action()
  }

  package var body: some View {
    let tint = kind.color(custom, scheme: scheme)
    HStack(alignment: .firstTextBaseline, spacing: 8) {
      Image(systemName: kind.symbol).foregroundStyle(tint).accessibilityHidden(true)
      if Action.self == EmptyView.self {
        label
      } else {
        ViewThatFits(in: .horizontal) {
          HStack(spacing: 0) {
            label.fixedSize()
            Spacer(minLength: MediaMetrics.gap)
            action.fixedSize()
          }
          VStack(alignment: .leading, spacing: 4) {
            label
            action
          }
        }
      }
    }
    .font(.callout)
    .lineLimit(nil).multilineTextAlignment(.leading)
    .fixedSize(horizontal: false, vertical: true)
    .buttonStyle(MediaButtonStyle(.inline))
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(.horizontal, 12).padding(.vertical, 10)
    .background(tint.opacity(scheme == .dark ? 0.12 : 0.07), in: .rect(cornerRadius: 11))
  }

  private var label: some View {
    Text(message).foregroundStyle(.primary)
      .accessibilityLabel("\(kind.rawValue)，\(message)")
  }
}
