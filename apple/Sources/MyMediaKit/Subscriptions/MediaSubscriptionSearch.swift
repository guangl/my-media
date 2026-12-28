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
    Section {
      MediaQueryFields(
        kind: kind, text: $text, season: $season, searching: lookup.pending != nil, submit: submit
      )
      .disabled(saving != nil)
      .onChange(of: query) { lookup.reset() }
      .onDisappear { lookup.cancel() }
    } footer: {
      VStack(alignment: .leading, spacing: 5) {
        if let source = library.data.sources?[kind.rawValue], !source.isEmpty {
          Text(source)
        }
        if kind == .avCode {
          Label("按完整番号精确匹配。能访问服务器的用户都可以查看订阅，请在可信网络中管理。", systemImage: "lock.shield")
        }
      }.font(.caption).foregroundStyle(.secondary)
    }
    if !lookup.message.isEmpty { Text(lookup.message).foregroundStyle(.secondary) }
    if !lookup.results.isEmpty {
      Section("搜索结果") {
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
  let searching: Bool
  let submit: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack(spacing: 10) {
        Image(systemName: kind == .avCode ? "lock.fill" : "magnifyingglass")
          .foregroundStyle(.secondary).accessibilityHidden(true)
        TextField(kind == .avCode ? "番号" : "作品名称", text: $text)
          .autocorrectionDisabled().privacySensitive(kind == .avCode)
          .submitLabel(.search).onSubmit(submit)
        if searching {
          ProgressView().controlSize(.small).accessibilityLabel("搜索中")
        } else {
          Button("搜索", action: submit)
            .buttonStyle(MediaButtonStyle(.primary))
            .disabled(MediaSubscriptionQuery(kind: kind, text: text, season: season) == nil)
        }
      }
      if kind == .series {
        let number = MediaSubscriptionQuery.seasonNumber(season)
        HStack {
          Text("季号")
          TextField("季号", text: $season)
            .frame(width: 52).multilineTextAlignment(.center)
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
          Text("按季订阅").font(.caption).foregroundStyle(.secondary)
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

  var body: some View {
    HStack(spacing: 12) {
      SubscriptionThumbnail(
        url: SubscriptionThumbnail.trustedURL(show.image, kind: kind.rawValue), symbol: kind.symbol)
      VStack(alignment: .leading, spacing: 4) {
        Text(show.displayTitle).font(.headline).lineLimit(2)
        let detail = show.detail
        if !detail.isEmpty {
          Text(detail).font(.caption).foregroundStyle(.secondary).lineLimit(2)
        }
      }.privacySensitive(kind == .avCode)
      Spacer(minLength: 0)
      if working {
        ProgressView().controlSize(.small).accessibilityLabel("保存中")
      } else if let existing {
        Button(existing.enabled == false ? "已暂停" : "已订阅", action: action)
          .buttonStyle(MediaButtonStyle()).accessibilityHint("管理订阅").fixedSize()
      } else {
        Button("订阅", action: action).buttonStyle(MediaButtonStyle(.primary)).fixedSize()
      }
    }.accessibilityElement(children: .contain)
  }
}
