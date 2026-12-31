import Foundation
import MyMediaUI
import SwiftUI

struct SubscriptionDetails: Decodable, Sendable {
  let title: String?
  let original: String?
  let date: String?
  let poster: String?
  let summary: String?
  let actors: String?
  let directors: String?
  let genres: String?
  let studio: String?

  var hasContent: Bool {
    [title, original, date, poster, summary, actors, directors, genres, studio]
      .contains { $0?.isEmpty == false }
  }
}

struct SubscriptionDetailsSheet: View {
  let show: SubscriptionShow
  let service: SubscriptionService
  let canPrepare: Bool
  var work: SubscriptionSnapshot.Item?
  var subscribe: (() -> Void)?
  var savedSeasons: Set<Int> = []
  var subscribeAll: (([Int]) -> Void)?
  @State private var seasons: [Int] = []
  @Environment(\.dismiss) private var dismiss
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var loaded: SubscriptionDetails?
  @State private var attempt = 0
  @State private var failure = ""

  private var details: SubscriptionDetails? { loaded ?? work?.preparation?.details }

  var body: some View {
    VStack(spacing: 8) {
      SubscriptionEditorHeader(removing: false, title: "作品资料")
      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          heading
          if let details, details.hasContent {
            information(details)
          } else if !canPrepare {
            MediaNotice("服务器未开启资料预取，仅显示已有信息。")
          } else if !failure.isEmpty {
            MediaNotice(failure, .warning) {
              MediaRetry("重新获取") { attempt += 1 }
            }
          } else {
            MediaLoading("正在获取作品资料…")
          }
        }.frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
      }.scrollBounceBehavior(.basedOnSize)
      if let subscribeAll, seasons.count > 1 {
        let complete = savedSeasons.isSuperset(of: seasons)
        Button {
          dismiss()
          subscribeAll(seasons)
        } label: {
          Text((complete ? "已订阅全部 " : "订阅全部 ") + String(seasons.count) + " 季")
            .frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.primary)).disabled(complete)
      }
      if let subscribe {
        Button {
          dismiss()
          subscribe()
        } label: {
          Label(seasons.count > 1 ? "订阅第 \(show.season ?? 1) 季" : "订阅", systemImage: "plus").frame(
            maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.primary))
      }
    }
    .padding(.horizontal, 22).padding(.top, 10).padding(.bottom, 20)
    .privacySensitive(show.kind == "av")
    .task(id: show.ref) {
      guard subscribeAll != nil else { return }
      seasons = (try? await service.seasons(for: show)) ?? []
    }
    .task(id: attempt) {
      guard canPrepare, details?.hasContent != true else { return }
      failure = ""
      do {
        loaded = try await service.details(for: show)
        if loaded == nil { failure = "资料源暂未返回这部作品的详细信息。" }
      } catch {
        if !Task.isCancelled { failure = error.localizedDescription }
      }
    }
    #if os(macOS)
      .frame(width: 500, height: 448).mediaPanelTheme()
    #else
      .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.medium, .large])
      .presentationDragIndicator(.visible)
    #endif
  }

  private var heading: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 14))
      : AnyLayout(HStackLayout(spacing: 16))
    let title = details?.title ?? show.displayTitle
    let original = details?.original ?? show.originalTitle
    return layout {
      ArtworkFrame(aspect: 2.0 / 3, radius: 12) {
        SubscriptionPosterImage(
          title: title,
          original: SubscriptionThumbnail.localURL(details?.poster, at: service.address)
            ?? work?.localPoster(at: service.address)
            ?? SubscriptionThumbnail.trustedURL(show.poster, kind: show.kind),
          preview: SubscriptionThumbnail.trustedURL(show.image, kind: show.kind),
          jacket: show.kind == "av" || work?.privateItem == true)
      }.frame(width: 104, height: 156).accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 7) {
        Text(title).font(.title.bold()).accessibilityAddTraits(.isHeader)
        if title != show.displayTitle { Text(show.displayTitle) }
        if let original, !original.isEmpty, original != title, original != show.displayTitle {
          Text(original).foregroundStyle(Color.subscriptionDetail)
        }
        if show.isFC2Credit {
          Text("出演关联待核实").font(.footnote).foregroundStyle(Color.subscriptionDetail)
        }
        if !show.detail.isEmpty {
          Text(show.detail).font(.subheadline).foregroundStyle(Color.subscriptionDetail)
        }
      }
    }.fixedSize(horizontal: false, vertical: true)
  }

  private func information(_ info: SubscriptionDetails) -> some View {
    VStack(alignment: .leading, spacing: 12) {
      if let summary = info.summary, !summary.isEmpty {
        Text(summary).lineSpacing(4)
      } else {
        Text("资料源暂未提供简介").foregroundStyle(Color.subscriptionDetail)
      }
      field("发行日期", info.date ?? show.releaseDate)
      field("类型", info.genres)
      field("导演", info.directors)
      field("演员", info.actors)
      field("制作", info.studio)
    }.fixedSize(horizontal: false, vertical: true)
  }

  @ViewBuilder private func field(_ label: String, _ value: String?) -> some View {
    if let value, !value.isEmpty {
      VStack(alignment: .leading, spacing: 4) {
        Text(label).font(.caption).foregroundStyle(Color.subscriptionDetail)
        Text(value)
      }
    }
  }
}

struct SubscriptionEditor: View {
  let service: SubscriptionService
  let key: String
  let show: SubscriptionShow
  let work: SubscriptionSnapshot.Item?
  var canPrepare = false
  var live = false
  let saved: () -> Void
  @State private var episodes = false
  @State private var presenting = false
  @State private var requested = false
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var message = ""
  @State private var working = false
  @State private var removing = false

  var body: some View {
    #if os(macOS)
      panel.frame(width: 448).mediaPanelTheme()
    #else
      ScrollView {
        panel
      }.scrollBounceBehavior(.basedOnSize)
        .presentationDetents(
          typeSize.isAccessibilitySize ? [.large] : [.height(canRetry ? 535 : 470), .large]
        )
        .presentationDragIndicator(.visible)
    #endif
  }

  var canRetry: Bool {
    live && !key.isEmpty && show.enabled == true && work?.status == "异常"
      && (show.kind == "movie" || show.kind == "series")
  }

  private var panel: some View {
    VStack(alignment: .leading, spacing: 16) {
      SubscriptionEditorHeader(removing: removing)
      if let work {
        SubscriptionWorkCard(item: work, address: service.address, show: show)
      } else {
        Text(show.displayTitle).font(.title2.bold())
          .privacySensitive(show.kind == SubscriptionKind.avCode.rawValue)
      }
      if removing {
        Text("停止追踪这部作品，已入库的文件会保留。").font(.callout)
      } else {
        HStack {
          Text(show.detail).font(.callout).foregroundStyle(Color.subscriptionDetail)
          Spacer(minLength: 4)
          Button("作品资料", systemImage: "info.circle") { presenting = true }
            .buttonStyle(MediaButtonStyle(.inline)).fixedSize()
            .mediaSheet(isPresented: $presenting) {
              SubscriptionDetailsSheet(
                show: show, service: service, canPrepare: canPrepare, work: work)
            }
        }
        if !key.isEmpty && work?.privateItem != true && show.kind != "av" {
          Button(show.kind == "movie" ? "影片状态" : "分集进度", systemImage: "list.bullet.rectangle") {
            episodes = true
          }.buttonStyle(MediaButtonStyle(.secondary))
            .mediaSheet(isPresented: $episodes) {
              SubscriptionEpisodeList(key: key, movie: show.kind == "movie", service: service)
            }
        }
        if requested {
          MediaNotice("已提交重新检索请求，请稍后在订阅列表查看结果。", .success)
        } else if let hint = work?.hint, !hint.isEmpty {
          MediaNotice(hint, work?.status == "异常" ? .warning : .info)
            .privacySensitive(work?.privateItem == true)
        }
        if canRetry && !requested {
          Button {
            retry()
          } label: {
            Label("重新检索资源", systemImage: "arrow.clockwise").frame(maxWidth: .infinity)
          }.buttonStyle(MediaButtonStyle(.secondary))
        }
      }
      if !message.isEmpty { MediaNotice(message, .error) }
      SubscriptionEditorActions(enabled: show.enabled == true, removing: $removing, update: update)
    }.padding([.horizontal, .bottom], 20).padding(.top, 10)
      .onChange(of: removing) { message = "" }
      .disabled(working).mediaDismissDisabled(working)
  }

  private func retry() {
    guard canRetry, !working, !requested else { return }
    working = true
    message = ""
    Task {
      defer { working = false }
      do {
        _ = try await service.send("refresh", .init(key: key))
        requested = true
      } catch { message = error.localizedDescription }
    }
  }

  private func update(_ remove: Bool) {
    working = true
    Task {
      defer { working = false }
      do {
        if remove {
          _ = try await service.send("delete", .init(key: key))
        } else {
          _ = try await service.send("toggle", .init(keys: [key], enabled: show.enabled != true))
        }
        saved()
      } catch { message = error.localizedDescription }
    }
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
