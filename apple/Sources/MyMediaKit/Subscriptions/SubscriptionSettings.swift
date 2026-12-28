import MyMediaUI
import SwiftUI

struct SubscriptionSettings: View {
  let service: SubscriptionService

  var body: some View {
    SubscriptionSettingsContent(service: service).id(service.address)
  }
}

private struct SubscriptionSettingsContent: View {
  let service: SubscriptionService
  @State private var data: SubscriptionSnapshot?
  @State private var personalLink = ""
  @State private var minutes = 15
  @State private var loading = false
  @State private var message = ""
  var body: some View {
    Group {
      // A Group with no rows has no task lifecycle inside a List or Form.
      if data == nil && message.isEmpty {
        MediaLoading("正在读取订阅设置").task { await update("state", .init()) }
      } else if loading {
        MediaLoading()
      }
      if let data {
        if data.interval == nil && data.anibt == nil {
          MediaInlineState("此服务没有提供可调整的订阅设置", icon: "gearshape")
        }
        if let current = data.interval {
          Section("检查间隔") {
            MediaAmount("检查周期", $minutes, 1...1440, "分钟", [5, 15, 30, 60, 120, 360, 1440])
            Button("保存") { perform("interval", .init(minutes: minutes)) }
              .buttonStyle(MediaButtonStyle(.primary)).disabled(minutes == current)
          }
        }
        if let feed = data.anibt {
          Section("AniBT 个人订阅") {
            Text("从 AniBT「我的订阅」复制个人 RSS 链接。同步最近发布的番剧，保留已有订阅。断开后暂停从这里导入的作品。").font(.caption)
            if let error = feed.error, !error.isEmpty { MediaNotice(error, .error) }
            if feed.connected {
              Text(
                "已连接 · 匹配 " + String(feed.matched ?? 0) + " 部 · 新增 " + String(feed.added ?? 0)
                  + " 部")
            }
            SecureField(feed.connected ? "粘贴新链接可更换" : "个人 RSS 链接", text: $personalLink)
              .mediaField()
            Button(feed.connected ? (personalLink.isEmpty ? "立即同步" : "更新并同步") : "连接并同步") {
              perform("anibt", .init(link: personalLink.isEmpty ? nil : personalLink))
              personalLink = ""
            }.buttonStyle(MediaButtonStyle(.primary)).disabled(
              !feed.connected && personalLink.isEmpty)
            if feed.connected {
              Button("断开", role: .destructive) {
                personalLink = ""
                perform("anibt", .init(disconnect: true))
              }.buttonStyle(MediaButtonStyle(.inline))
            }
          }.disabled(loading).onDisappear { personalLink = "" }
        }

      }
      if !message.isEmpty {
        MediaNotice(message, .error) {
          MediaRetry("重新加载") { perform("state") }
        }
      }
    }.disabled(loading)
  }
  private func perform(_ action: String, _ request: SubscriptionRequest = .init()) {
    Task { await update(action, request) }
  }
  private func update(_ action: String, _ request: SubscriptionRequest) async {
    loading = true
    defer { loading = false }
    do {
      if action != "state" { _ = try await service.send(action, request) }
      let snapshot = try await service.state()
      data = snapshot
      minutes = snapshot.interval ?? 15
      message = ""
    } catch { message = error.localizedDescription }
  }
}

extension SubscriptionSettings {
  init(address: String) { self.init(service: SubscriptionService(address: address)) }
}
