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
          Label("按完整番号精确匹配。能访问服务器的用户都可以查看订阅，请在可信网络中管理。", systemImage: "info.circle")
        }
      }.font(.caption).foregroundStyle(Color.subscriptionDetail)
    }.subscriptionRow()
    SubscriptionSearchResults { results }
  }

  @ViewBuilder private var results: some View {
    if !lookup.message.isEmpty {
      MediaNotice(lookup.message, lookup.noMatches ? .info : .error).subscriptionRow()
    }
    if !lookup.results.isEmpty {
      SubscriptionHeading(title: "搜索结果", count: "共 \(lookup.results.count) 项")
      ForEach(lookup.results) { result in
        let key = library.key(for: result.show, kind: kind)
        let existing = key.flatMap { library.data.shows[$0] }
        MediaSubscriptionResult(
          kind: kind, show: result.show, existing: existing, working: saving == result.id,
          service: service, canPrepare: library.data.canPrepare == true,
          savedSeasons: Set(
            library.data.shows.values.compactMap {
              $0.kind == "series" && $0.ref == result.show.ref ? $0.season : nil
            }),
          subscribeAll: kind == .series ? { save(result, seasons: $0) } : nil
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

  private func save(_ result: SubscriptionCandidate, seasons: [Int]? = nil) {
    guard saving == nil else { return }
    saving = result.id
    lookup.message = ""
    Task {
      defer { saving = nil }
      do {
        _ = try await service.send(
          seasons == nil ? "save" : "saveSeasons", .init(show: result.show, seasons: seasons))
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
        MediaSettingRow("季号") {
          HStack(spacing: 8) {
            if !typeSize.isAccessibilitySize {
              Text("按季订阅").font(.caption).foregroundStyle(Color.subscriptionDetail)
            }
            Button("减少季号", systemImage: "minus") { season = String((number ?? 1) - 1) }
              .buttonStyle(MediaButtonStyle(.icon)).disabled((number ?? 1) <= 1)
            TextField("季号", text: $season)
              .multilineTextAlignment(.center).mediaField().frame(width: min(108, seasonWidth + 12))
              .onSubmit(submit)
              #if os(iOS)
                .keyboardType(.numberPad)
              #endif
            Button("增加季号", systemImage: "plus") { season = String((number ?? 1) + 1) }
              .buttonStyle(MediaButtonStyle(.icon)).disabled((number ?? 1) >= 999)
          }
        }
        if number == nil {
          MediaNotice("请输入 1 到 999 之间的季号", .warning)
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
  let service: SubscriptionService
  let canPrepare: Bool
  var savedSeasons: Set<Int> = []
  var subscribeAll: (([Int]) -> Void)?
  var credit: PerformerCredit?
  @State private var presenting = false
  let action: () -> Void

  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
      : AnyLayout(HStackLayout(spacing: 14))
    layout {
      Button {
        presenting = true
      } label: {
        HStack(spacing: 12) {
          SubscriptionThumbnail(
            url: credit?.cover(at: service.address)
              ?? SubscriptionThumbnail.trustedURL(show.image, kind: kind.rawValue),
            symbol: kind.symbol, show: show)
          VStack(alignment: .leading, spacing: 6) {
            Text(credit?.title ?? show.displayTitle).font(.headline).lineLimit(
              typeSize.isAccessibilitySize ? nil : 2)
            if credit?.title != nil {
              Text(show.displayTitle).font(.subheadline).foregroundStyle(Color.subscriptionDetail)
            }
            if credit != nil && show.isFC2Credit {
              Text("出演关联待核实").font(.footnote).foregroundStyle(Color.subscriptionDetail)
            }
            let detail = credit?.label ?? show.detail(includingSource: kind != .series)
            if !detail.isEmpty {
              Text(detail).font(.footnote).foregroundStyle(Color.subscriptionDetail)
            }
          }.frame(maxWidth: .infinity, alignment: .leading)
          Image(systemName: "chevron.right").font(.caption.bold()).foregroundStyle(.secondary)
            .padding(.trailing, 8)
        }.contentShape(Rectangle())
      }.buttonStyle(MediaCardButtonStyle())
        .accessibilityHint("查看作品资料")
        .help("查看作品资料")
        .mediaSheet(isPresented: $presenting) {
          SubscriptionDetailsSheet(
            show: show, service: service, canPrepare: canPrepare,
            subscribe: existing == nil ? action : nil, savedSeasons: savedSeasons,
            subscribeAll: subscribeAll)
        }
      if working {
        MediaLoading().controlSize(.small).accessibilityLabel("保存中")
      } else {
        control
      }
    }
    .privacySensitive(kind == .avCode)
    .accessibilityElement(children: .contain)
    .subscriptionRow(vertical: 9)
  }

  private var control: some View {
    let title = existing == nil ? "订阅" : existing?.enabled == false ? "已暂停" : "已订阅"
    let icon = existing == nil ? "plus" : existing?.enabled == false ? "pause.fill" : "checkmark"
    return Button(title, systemImage: icon, action: action)
      .buttonStyle(MediaButtonStyle(existing == nil ? .primary : .secondary)).fixedSize()
      .accessibilityLabel([title, show.displayTitle, show.detail].joined(separator: "，"))
      .accessibilityHint(existing == nil ? "添加作品订阅" : "管理订阅")
  }
}
