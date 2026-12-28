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
      if let subscribe {
        Button {
          dismiss()
          subscribe()
        } label: {
          Label("订阅", systemImage: "plus").frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.primary))
      }
    }
    .padding(.horizontal, 22).padding(.top, 10).padding(.bottom, 20)
    .privacySensitive(show.kind == "av")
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
