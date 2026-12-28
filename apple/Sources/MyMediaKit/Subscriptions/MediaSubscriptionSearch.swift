import MyMediaUI
import SwiftUI

/// A search runs once per explicit submission. Unlike the anime calendar,
/// returning to this page or crossing midnight never replays a private query.
struct MediaSubscriptionSearch: View {
  let kind: SubscriptionKind
  let library: SubscriptionLibrary
  let service: SubscriptionService
  let refresh: () async -> Void
  let manage: (String) -> Void
  @State private var text = ""
  @State private var season = "1"
  @State private var lookup = MediaSubscriptionLookup()
  @State private var saving: SubscriptionID?

  private var query: MediaSubscriptionQuery? {
    MediaSubscriptionQuery(kind: kind, text: text, season: season)
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      MediaQueryFields(
        kind: kind, text: $text, season: $season, searching: lookup.pending != nil, submit: submit
      )
      .disabled(saving != nil)
      .onChange(of: query) { lookup.reset() }
      .onDisappear { lookup.cancel() }

      VStack(alignment: .leading, spacing: 5) {
        if let source = library.data.sources?[kind.rawValue], !source.isEmpty {
          Text(source)
        }
        if kind == .avCode {
          Label("按完整番号精确匹配。能访问服务器的用户都可以查看订阅，请在可信网络中管理。", systemImage: "lock.shield")
        }
      }.font(.caption).foregroundStyle(Color.subscriptionDetail)
    }.subscriptionRow()
    if !lookup.message.isEmpty {
      Text(lookup.message).foregroundStyle(Color.subscriptionDetail).subscriptionRow()
    }
    if !lookup.results.isEmpty {
      SubscriptionHeading(title: "搜索结果", count: "共 \(lookup.results.count) 项")
      ForEach(lookup.results) { result in
        let key = library.key(for: result.show, kind: kind)
        let existing = key.flatMap { library.data.shows[$0] }
        MediaSubscriptionResult(
          kind: kind, show: result.show, existing: existing, working: saving == result.id
        ) {
          if let key { manage(key) } else { save(result) }
        }.disabled(saving != nil)
      }
    }
  }

  private func submit() {
    guard let query, saving == nil else { return }
    lookup.submit(query, find: service.find)
  }

  private func save(_ result: SubscriptionCandidate) {
    guard saving == nil else { return }
    saving = result.id
    lookup.message = ""
    Task {
      defer { saving = nil }
      do {
        _ = try await service.send("save", .init(show: result.show))
        await refresh()
      } catch { lookup.message = error.localizedDescription }
    }
  }
}

struct MediaQueryFields: View {
  let kind: SubscriptionKind
  @Binding var text: String
  @Binding var season: String
  @Environment(\.dynamicTypeSize) private var typeSize
  @ScaledMetric private var seasonWidth: CGFloat = 52
  let searching: Bool
  let submit: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      SubscriptionQueryBar(
        placeholder: kind == .avCode ? "输入完整番号" : kind == .series ? "搜索剧名" : "搜索片名",
        text: $text, confidential: kind == .avCode, searching: searching,
        canSubmit: MediaSubscriptionQuery(kind: kind, text: text, season: season) != nil,
        submit: submit)
      if kind == .series {
        let number = MediaSubscriptionQuery.seasonNumber(season)
        HStack(spacing: 10) {
          Text("季号")
          TextField("季号", text: $season)
            .frame(width: seasonWidth).multilineTextAlignment(.center)
            .textFieldStyle(.roundedBorder)
            .onSubmit(submit)
            #if os(iOS)
              .keyboardType(.numberPad)
            #endif
          Stepper(
            "季号",
            value: Binding(get: { number ?? 1 }, set: { season = String($0) }),
            in: 1...999
          ).labelsHidden()
          Spacer()
          if !typeSize.isAccessibilitySize {
            Text("按季订阅").font(.caption).foregroundStyle(Color.subscriptionDetail)
          }
        }
        if number == nil {
          Text("请输入 1 到 999 之间的季号").font(.caption).foregroundStyle(.orange)
        }
      }
    }.padding(.vertical, 4)
  }
}

struct MediaSubscriptionResult: View {
  let kind: SubscriptionKind
  let show: SubscriptionShow
  let existing: SubscriptionShow?
  let working: Bool
  let action: () -> Void

  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    HStack(spacing: 14) {
      SubscriptionThumbnail(
        url: SubscriptionThumbnail.trustedURL(show.image, kind: kind.rawValue), symbol: kind.symbol,
        show: show)
      let layout =
        typeSize.isAccessibilitySize
        ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
        : AnyLayout(HStackLayout(spacing: 8))
      layout {
        VStack(alignment: .leading, spacing: 6) {
          Text(show.displayTitle).font(.headline).lineLimit(typeSize.isAccessibilitySize ? nil : 2)
          let detail = show.detail(includingSource: kind != .series)
          if !detail.isEmpty {
            Text(detail).font(.footnote).foregroundStyle(Color.subscriptionDetail)
          }
        }.frame(maxWidth: .infinity, alignment: .leading)
        if working {
          ProgressView().controlSize(.small).accessibilityLabel("保存中")
        } else {
          control
        }
      }
    }
    .privacySensitive(kind == .avCode)
    .accessibilityElement(children: .contain)
    .subscriptionRow(vertical: 9)
  }

  private var control: some View {
    let title = existing == nil ? "订阅" : existing?.enabled == false ? "已暂停" : "已订阅"
    let icon = existing == nil ? "plus" : existing?.enabled == false ? "pause.fill" : "checkmark"
    let color =
      existing == nil ? MediaPalette.link(custom, scheme: scheme) : Color.subscriptionDetail
    return Button(action: action) {
      Label(title, systemImage: icon).labelStyle(.titleAndIcon)
        .font(.subheadline.weight(.semibold)).foregroundStyle(color)
        .padding(.horizontal, 12).padding(.vertical, 7).frame(minHeight: 34)
        .background(color.opacity(0.12), in: Capsule())
        .frame(minHeight: 44).fixedSize()
    }
    .buttonStyle(MediaCardButtonStyle())
    .accessibilityLabel([title, show.displayTitle, show.detail].joined(separator: "，"))
    .accessibilityHint(existing == nil ? "添加作品订阅" : "管理订阅")
  }
}
