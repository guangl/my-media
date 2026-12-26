import Foundation
import MyMediaUI
import SwiftUI

struct PersonRuleList: View {
  let rules: [PersonRule]
  let service: SubscriptionService
  let refresh: () async -> Void

  @State private var expanded = false

  var body: some View {
    if !rules.isEmpty {
      SubscriptionHeading(title: "人物订阅", count: "共 \(rules.count) 人")
      ForEach(rules.prefix(expanded ? rules.count : 3)) { rule in
        if let scope = rule.scope {
          PersonRuleControls(rule: rule, service: service, refresh: refresh, identity: scope)
            .privacySensitive(scope.kind == .avCode)
            .subscriptionRow()
        }
      }
      if rules.count > 3 {
        Button(expanded ? "收起" : "查看全部人物", systemImage: expanded ? "chevron.up" : "chevron.down") {
          expanded.toggle()
        }.buttonStyle(MediaButtonStyle(.inline)).subscriptionRow()
      }
    }
  }
}

struct PersonRuleControls: View {
  let rule: PersonRule
  let service: SubscriptionService
  let refresh: () async -> Void
  var identity: PersonScope?
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.colorScheme) private var scheme
  @State private var working = false
  @State private var removing = false
  @State private var message = ""

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 12) {
        if let identity, !typeSize.isAccessibilitySize {
          SubscriptionMonogram(name: rule.name, scope: identity)
        }
        let layout =
          typeSize.isAccessibilitySize
          ? AnyLayout(VStackLayout(alignment: .leading))
          : AnyLayout(HStackLayout(spacing: 8))
        layout {
          VStack(alignment: .leading, spacing: 4) {
            if let identity {
              Text(rule.name).font(.headline).accessibilityValue(rule.ref).help(rule.ref)
              Text(identity.kind.label + " · " + identity.role.label + " · 新增 \(rule.added) 项")
                .font(.subheadline).foregroundStyle(Color.subscriptionDetail)
            } else {
              Text("已新增 \(rule.added) 项").font(.headline)
            }
            if rule.checkedAt > 0 {
              let date = Date(timeIntervalSince1970: rule.checkedAt)
              Text("上次检查 " + date.formatted(.dateTime.month().day().hour().minute()))
                .font(.caption).foregroundStyle(Color.subscriptionDetail)
            }
          }.frame(maxWidth: .infinity, alignment: .leading)
          if working {
            ProgressView().controlSize(.small).accessibilityLabel("更新中")
          } else {
            controls
          }
        }
      }
      if !rule.error.isEmpty { Text(rule.error).font(.footnote).foregroundStyle(.red) }
      if !message.isEmpty { Text(message).font(.footnote).foregroundStyle(.red) }
    }
    .mediaCard()
    .confirmationDialog("取消人物订阅？", isPresented: $removing, titleVisibility: .visible) {
      Button("取消人物订阅", role: .destructive) { update("unfollow") }
      Button("保留订阅", role: .cancel) {}
    } message: {
      Text("已添加的作品订阅将会保留。")
    }
  }

  private var controls: some View {
    Menu {
      Button("检查更新", systemImage: "arrow.clockwise") { update("refresh") }.disabled(!rule.enabled)
      Button(rule.enabled ? "暂停订阅" : "恢复订阅", systemImage: rule.enabled ? "pause" : "play") {
        update("toggle", enabled: !rule.enabled)
      }
      Button("取消人物订阅", systemImage: "trash", role: .destructive) { removing = true }
    } label: {
      HStack(spacing: 5) {
        Text(rule.enabled ? "订阅中" : "已暂停").font(.subheadline.weight(.medium))
        Image(systemName: "chevron.down").font(.caption.bold())
      }
      .foregroundStyle(rule.enabled ? MediaPalette.tint(scheme) : Color.subscriptionDetail)
      .frame(minWidth: 60, minHeight: 44)
      .contentShape(Rectangle())
    }
    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
    .accessibilityHint("管理\(rule.name)的新作订阅")
  }

  private func update(_ operation: String, enabled: Bool? = nil) {
    guard !working else { return }
    working = true
    message = ""
    Task {
      defer { working = false }
      do {
        _ = try await service.send(
          "people", .init(key: rule.key, enabled: enabled, operation: operation))
        await refresh()
      } catch { message = error.localizedDescription }
    }
  }
}
