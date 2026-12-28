import MyMediaUI
import SwiftUI

extension Color {
  // Keep smaller secondary labels readable on both the page and card surfaces.
  static var subscriptionDetail: Self { .primary.opacity(0.7) }
}

private struct SubscriptionListStyle: ViewModifier {
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom

  func body(content: Content) -> some View {
    content.listStyle(.plain)
      .scrollContentBackground(.hidden)
      .background(MediaPalette.surface(scheme))
      .tint(MediaPalette.link(custom, scheme: scheme))
      .scrollDismissesKeyboard(.interactively)
  }
}

extension View {
  func subscriptionList() -> some View { modifier(SubscriptionListStyle()) }

  func subscriptionRow(vertical: CGFloat = 6) -> some View {
    frame(maxWidth: 780, alignment: .leading)
      .frame(maxWidth: .infinity, alignment: .center)
      .listRowInsets(EdgeInsets(top: vertical, leading: 16, bottom: vertical, trailing: 16))
      .listRowBackground(Color.clear)
      .listRowSeparator(.hidden)
  }
}

struct SubscriptionHeading: View {
  let title: String
  let count: String

  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
      : AnyLayout(HStackLayout(alignment: .firstTextBaseline))
    layout {
      Text(title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
        .frame(maxWidth: .infinity, alignment: .leading)
      Text(count).font(.subheadline).foregroundStyle(Color.subscriptionDetail).monospacedDigit()
    }.padding(.top, 10).subscriptionRow()
  }
}

struct SubscriptionQueryBar: View {
  let placeholder: String
  @Binding var text: String
  var confidential = false
  var searching = false
  var canSubmit = false
  var submit: (() -> Void)?
  @FocusState private var focused: Bool
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .trailing, spacing: 10))
      : AnyLayout(HStackLayout(spacing: 10))
    layout {
      HStack(spacing: 8) {
        Image(systemName: confidential ? "lock.fill" : "magnifyingglass")
          .foregroundStyle(Color.subscriptionDetail).accessibilityHidden(true)
        TextField(placeholder, text: $text)
          .textFieldStyle(.plain).focused($focused).autocorrectionDisabled()
          .privacySensitive(confidential || submit == nil)
          .submitLabel(.search).onSubmit(search)
        #if os(iOS)
          if focused && !text.isEmpty {
            Button("清除输入", systemImage: "xmark.circle.fill") { text = "" }
              .labelStyle(.iconOnly).buttonStyle(.plain)
              .foregroundStyle(Color.subscriptionDetail)
              .frame(minWidth: 44, minHeight: 44)
          }
        #endif
      }
      .padding(.horizontal, 12).padding(.vertical, typeSize.isAccessibilitySize ? 8 : 0)
      .frame(minHeight: 44)
      .mediaFieldSurface(focused: focused, radius: 13)
      .contentShape(Rectangle()).onTapGesture { focused = true }
      if submit != nil {
        Button("搜索", action: search)
          .buttonStyle(MediaButtonStyle(.primary)).fixedSize()
          .disabled(!canSubmit || searching)
          .opacity(searching ? 0 : 1)
          .overlay {
            if searching {
              ProgressView().controlSize(.small).accessibilityLabel("查询中")
            }
          }
      }
    }
  }

  private func search() {
    guard canSubmit, !searching else { return }
    focused = false
    submit?()
  }
}

struct SubscriptionMonogram: View {
  let name: String
  let scope: PersonScope
  @Environment(\.colorScheme) private var scheme

  private var color: Color {
    switch scope.role {
    case .director: .indigo
    case .actress: .purple
    case .actor: MediaPalette.tint(scheme)
    }
  }

  var body: some View {
    Group {
      if scope.kind == .avCode {
        Image(systemName: "lock.fill")
      } else {
        Text(String(name.prefix(1)).uppercased())
      }
    }
    .font(.system(size: 19, weight: .semibold))
    .foregroundStyle(scheme == .dark ? .white : .primary)
    .frame(width: 48, height: 48)
    .background(color.opacity(scheme == .dark ? 0.35 : 0.14).gradient, in: Circle())
    .overlay(Circle().strokeBorder(color.opacity(0.15)))
    .accessibilityHidden(true)
  }
}
