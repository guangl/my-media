import MyMediaUI
import SwiftUI

struct PersonCover: View {
  let person: SubscriptionPerson
  let scope: PersonScope
  let rule: PersonRule?
  let canFollow: Bool
  let following: Bool
  let follow: () -> Void
  @Environment(\.dynamicTypeSize) private var typeSize

  #if os(iOS)
    @Environment(\.verticalSizeClass) private var heightClass
    private var horizontal: Bool { heightClass == .compact && typeSize < .xxLarge }
  #else
    private var horizontal: Bool { false }
  #endif

  var body: some View {
    let layout =
      horizontal
      ? AnyLayout(HStackLayout(spacing: 24))
      : AnyLayout(VStackLayout(alignment: .leading, spacing: 20))
    layout {
      identity
      action.fixedSize(horizontal: horizontal, vertical: true)
    }
    .frame(minHeight: horizontal ? nil : 152, alignment: .leading)
    .padding(.trailing, typeSize >= .xxLarge ? 0 : horizontal ? 220 : 98)
    .foregroundStyle(.white)
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(22)
    .background(SubscriptionLandscape())
    .clipShape(.rect(cornerRadius: 22, style: .continuous))
    .subscriptionRow()
  }

  private var identity: some View {
    VStack(alignment: .leading, spacing: 8) {
      Label(scope.kind.label + " · " + scope.role.label, systemImage: scope.kind.symbol)
        .labelStyle(.titleAndIcon)
        .font(.subheadline.weight(.semibold)).foregroundStyle(MediaPalette.accent)
      Text(person.name)
        .font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
        .accessibilityAddTraits(.isHeader)
        .accessibilityValue(person.ref).help(person.ref)
      if !person.hint.isEmpty {
        Text(person.hint).font(.subheadline).fixedSize(horizontal: false, vertical: true)
      }
    }
  }

  @ViewBuilder private var action: some View {
    if let rule {
      Label(
        rule.enabled ? "已订阅新作" : "已暂停",
        systemImage: rule.enabled ? "checkmark.circle.fill" : "pause.circle.fill"
      ).font(.headline).foregroundStyle(MediaPalette.accent)
    } else if following {
      ProgressView().tint(.white).accessibilityLabel("正在订阅").frame(minHeight: 44)
    } else if canFollow {
      Button(action: follow) {
        HStack(spacing: 7) {
          if !typeSize.isAccessibilitySize {
            Image(systemName: "plus").accessibilityHidden(true)
          }
          Text("订阅新作")
        }
        .font(.headline).foregroundStyle(MediaPalette.background)
        .padding(.vertical, 9).padding(.horizontal, 18).frame(minHeight: 44)
        .background(MediaPalette.accent, in: Capsule())
      }
      .buttonStyle(MediaCardButtonStyle())
      .accessibilityHint(scope.kind == .series ? "新收录的参演剧集将按季加入订阅" : "新收录的作品将自动加入订阅")
    }
  }
}
