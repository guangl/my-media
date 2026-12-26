import Foundation
import SwiftUI

struct PersonRuleList: View {
  let rules: [PersonRule]
  let service: SubscriptionService
  let refresh: () async -> Void

  var body: some View {
    if !rules.isEmpty {
      DisclosureGroup("人物订阅 · \(rules.count)") {
        ForEach(rules) { rule in
          if let scope = rule.scope {
            VStack(alignment: .leading, spacing: 5) {
              Text(rule.name).font(.headline)
              Text(scope.kind.label + " · " + scope.role.label + " · " + rule.ref)
                .font(.caption).foregroundStyle(.secondary)
              PersonRuleControls(rule: rule, service: service, refresh: refresh)
            }.privacySensitive(scope.kind == .avCode).padding(.vertical, 4)
          }
        }
      }
    }
  }
}

struct PersonRuleControls: View {
  let rule: PersonRule
  let service: SubscriptionService
  let refresh: () async -> Void
  @State private var working = false
  @State private var removing = false
  @State private var message = ""

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack {
        VStack(alignment: .leading, spacing: 3) {
          Text((rule.enabled ? "已订阅新作" : "已暂停") + " · 已新增 \(rule.added) 项")
          if rule.checkedAt > 0 {
            let date = Date(timeIntervalSince1970: rule.checkedAt)
            Text("上次检查 " + date.formatted(.dateTime.month().day().hour().minute()))
              .foregroundStyle(.secondary)
          }
        }.font(.caption)
        Spacer()
        if working {
          ProgressView().controlSize(.small).accessibilityLabel("更新中")
        } else {
          Menu("管理", systemImage: "ellipsis.circle") {
            Button("检查更新") { update("refresh") }.disabled(!rule.enabled)
            Button(rule.enabled ? "暂停订阅" : "恢复订阅") { update("toggle", enabled: !rule.enabled) }
            Button("取消人物订阅", role: .destructive) { removing = true }
          }.fixedSize()
        }
      }
      if !rule.error.isEmpty { Text(rule.error).font(.caption).foregroundStyle(.orange) }
      if !message.isEmpty { Text(message).font(.caption).foregroundStyle(.orange) }
    }
    .confirmationDialog("取消人物订阅？", isPresented: $removing, titleVisibility: .visible) {
      Button("取消人物订阅", role: .destructive) { update("unfollow") }
      Button("保留订阅", role: .cancel) {}
    } message: {
      Text("已添加的作品订阅将会保留。")
    }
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
