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
      MediaSearchField(
        placeholder, text: $text, loading: searching, focus: $focused,
        icon: confidential ? "lock.fill" : "magnifyingglass"
      )
      .autocorrectionDisabled()
      .privacySensitive(confidential || submit == nil)
      .onSubmit(search)
      if submit != nil {
        Button("搜索", action: search)
          .buttonStyle(MediaButtonStyle(.primary)).fixedSize()
          .disabled(!canSubmit || searching)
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

struct SubscriptionWorkCard: View {
  let item: SubscriptionSnapshot.Item
  let address: String
  let show: SubscriptionShow?
  var expanded = false
  @Environment(\.dynamicTypeSize) private var typeSize

  private var tint: Color {
    switch item.status {
    case "异常", "待补齐": .orange
    case "订阅中", "已完成": .green
    case "下载中": .accentColor
    default: .secondary
    }
  }

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
      : AnyLayout(HStackLayout(spacing: 12))
    layout {
      let symbol = item.kind.flatMap(SubscriptionKind.init)?.symbol ?? "photo"
      SubscriptionThumbnail(
        url: item.localPoster(at: address) ?? item.thumbnail, symbol: symbol, show: show,
        jacket: item.privateItem)
      VStack(alignment: .leading, spacing: 6) {
        HStack {
          Text(item.typeName).foregroundStyle(Color.subscriptionDetail)
          Spacer(minLength: 4)
          HStack(spacing: 5) {
            Circle().fill(tint).frame(width: 7, height: 7)
            Text(item.status).fontWeight(.medium)
          }.padding(.horizontal, 8).padding(.vertical, 3)
            .background(tint.opacity(0.13), in: Capsule())
        }.font(.caption)
        Text(item.title).font(expanded ? .title2.bold() : .headline).lineLimit(
          expanded || typeSize.isAccessibilitySize ? nil : 2
        ).fixedSize(horizontal: false, vertical: true)
          .privacySensitive(item.privateItem)
        layout {
          Text(item.progress).monospacedDigit()
          if item.updated > 0 {
            Text(
              Date(timeIntervalSince1970: item.updated).formatted(.dateTime.month().day()) + " 更新")
          }
        }.font(.caption).foregroundStyle(Color.subscriptionDetail)
        if let fraction = subscriptionFraction(item.progress) {
          GeometryReader { bounds in
            Capsule().fill(tint).frame(width: bounds.size.width * fraction)
          }.frame(height: 5).background(.quaternary, in: Capsule())
            .accessibilityHidden(true)
        }
      }
    }.accessibilityElement(children: .combine)
  }
}

struct SubscriptionEditorHeader: View {
  let removing: Bool
  var title = "管理订阅"
  @Environment(\.dismiss) private var dismiss
  @State private var hovered = false

  var body: some View {
    HStack {
      Text(removing ? "确认取消订阅？" : title)
        .font(.system(size: 15, weight: .semibold)).accessibilityAddTraits(.isHeader)
      Spacer()
      Button {
        dismiss()
      } label: {
        Image(systemName: "xmark").font(.system(size: 14, weight: .medium))
          .foregroundStyle(hovered ? Color.primary : .secondary)
          .frame(width: 44, height: 44)
          .background(Color.primary.opacity(hovered ? 0.09 : 0), in: Circle())
          .contentShape(Circle())
      }.buttonStyle(.plain).onHover { hovered = $0 }
        .accessibilityLabel("关闭").keyboardShortcut(.cancelAction)
    }
  }
}

struct SubscriptionEditorActions: View {
  let enabled: Bool
  @Binding var removing: Bool
  let update: (Bool) -> Void
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(spacing: 10))
      : AnyLayout(HStackLayout(spacing: 10))
    layout {
      if removing {
        Button {
          removing = false
        } label: {
          Text("保留订阅").frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.secondary))
        Button(role: .destructive) {
          update(true)
        } label: {
          Text("确认取消").frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.primary))
      } else {
        Button(role: .destructive) {
          removing = true
        } label: {
          Label("取消订阅", systemImage: "trash").frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.secondary))
        Button {
          update(false)
        } label: {
          Label(enabled ? "暂停订阅" : "恢复订阅", systemImage: enabled ? "pause.fill" : "play.fill")
            .foregroundStyle(.tint).frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.secondary))
      }
    }
  }
}
