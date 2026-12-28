import MyMediaUI
import SwiftUI

struct VideoSubscriptionBrowser: View {
  let kind: SubscriptionKind
  let library: SubscriptionLibrary
  let service: SubscriptionService
  let refresh: () async -> Void
  let manage: (String) -> Void
  var message = ""
  let openPerson: (PersonScope, SubscriptionPerson) -> Void
  @State private var lookup = PersonLookup()
  @State private var role: PersonRole?

  var body: some View {
    List {
      if library.data.preview {
        Text("验收副本 · 仅模拟匹配").font(.footnote).subscriptionRow()
      }
      if library.data.people != nil {
        Picker("搜索方式", selection: $role) {
          Text(kind == .avCode ? "番号" : kind == .series ? "剧名" : "片名").tag(PersonRole?.none)
          ForEach(PersonRole.choices(for: kind), id: \.self) { option in
            Text(option.label).tag(Optional(option))
          }
        }.pickerStyle(.segmented).labelsHidden()
          .controlSize(.large)
          .onChange(of: role) { lookup.reset() }
          .subscriptionRow(vertical: 10)
      }
      if library.data.people != nil, let role, let scope = PersonScope(kind: kind, role: role) {
        PersonSubscriptionSearch(
          scope: scope, library: library, service: service, lookup: lookup, openPerson: openPerson
        ).id(role)
      } else {
        MediaSubscriptionSearch(
          kind: kind, library: library, service: service, refresh: refresh, manage: manage)
      }
      if !message.isEmpty { Text(message).subscriptionRow() }
    }
    .subscriptionList()
    .refreshable { await refresh() }
    .onDisappear { lookup.cancel() }
  }
}

private struct PersonSubscriptionSearch: View {
  let scope: PersonScope
  let library: SubscriptionLibrary
  let service: SubscriptionService
  let lookup: PersonLookup
  let openPerson: (PersonScope, SubscriptionPerson) -> Void
  @State private var text = ""
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    Group {
      search
      if !lookup.message.isEmpty {
        Text(lookup.message).foregroundStyle(Color.subscriptionDetail).subscriptionRow()
      }
    }
    .privacySensitive(scope.kind == .avCode)
  }

  @ViewBuilder private var search: some View {
    VStack(alignment: .leading, spacing: 10) {
      SubscriptionQueryBar(
        placeholder: "搜索" + scope.role.label + "姓名", text: $text,
        confidential: scope.kind == .avCode, searching: lookup.pending != nil,
        canSubmit: scope.search(text) != nil, submit: submit
      )
      .onChange(of: text) { lookup.reset() }
      let source = library.data.sources?[scope.kind.rawValue]?.components(separatedBy: " · ").first
      if scope.kind == .avCode {
        Label("搜索会将姓名发送给\(source ?? "私密来源")。能访问服务器的用户都能查看订阅。", systemImage: "lock.shield")
          .font(.footnote).foregroundStyle(Color.subscriptionDetail)
      } else if let source, !source.isEmpty {
        Text("人物资料来自 " + source).font(.footnote).foregroundStyle(Color.subscriptionDetail)
      }
      if text.isEmpty && lookup.matches.isEmpty {
        VStack(spacing: 8) {
          Image(systemName: scope.kind == .avCode ? "lock.shield" : "person.crop.circle")
            .font(.largeTitle).foregroundStyle(.secondary).accessibilityHidden(true)
          Text("按" + scope.role.label + "订阅").font(.headline)
          Text("搜索姓名后，可选择已有作品或订阅新作。").font(.subheadline)
            .foregroundStyle(Color.subscriptionDetail)
        }.multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.vertical, 32)
      }
    }.subscriptionRow()
    if !lookup.matches.isEmpty {
      SubscriptionHeading(title: "选择" + scope.role.label, count: "共 \(lookup.matches.count) 人")
      ForEach(lookup.matches) { person in
        Button {
          openPerson(scope, person)
        } label: {
          HStack(spacing: 12) {
            if !typeSize.isAccessibilitySize {
              SubscriptionMonogram(name: person.name, scope: scope)
            }
            VStack(alignment: .leading, spacing: 4) {
              Text(person.name).font(.headline)
              if !person.hint.isEmpty {
                Text(person.hint).font(.subheadline).foregroundStyle(Color.subscriptionDetail)
                  .lineLimit(typeSize.isAccessibilitySize ? nil : 2)
              }
              Text(person.sourceLabel).font(.caption).foregroundStyle(Color.subscriptionDetail)
            }
            Spacer(minLength: 0)
            if let rule = scope.rule(for: person, in: library.data) {
              Image(systemName: rule.enabled ? "checkmark.circle.fill" : "pause.circle.fill")
                .foregroundStyle(.tint).accessibilityLabel(rule.enabled ? "已订阅" : "已暂停")
            }
            Image(systemName: "chevron.right").font(.caption.bold())
              .foregroundStyle(Color.subscriptionDetail).accessibilityHidden(true)
          }.mediaCard()
        }.buttonStyle(MediaCardButtonStyle()).disabled(lookup.pending != nil)
          .accessibilityHint("查看作品").subscriptionRow()
      }
    }
  }

  private func submit() {
    lookup.search(text, scope: scope, service: service)
  }
}

struct PersonWorks: View {
  let scope: PersonScope
  let person: SubscriptionPerson
  let library: SubscriptionLibrary
  let service: SubscriptionService
  let refresh: () async -> Void
  let manage: (String) -> Void
  @State private var lookup = PersonLookup()
  @State private var requested = false
  private var works: [SubscriptionCandidate] { lookup.works }
  @State private var message = ""
  @State private var following = false
  @State private var saving: SubscriptionID?

  private var busy: Bool { following || saving != nil }

  var body: some View {
    Group {
      if lookup.selected != nil {
        details
      } else if !lookup.message.isEmpty {
        VStack(alignment: .leading, spacing: 12) {
          Text(lookup.message)
          Button("重新加载", systemImage: "arrow.clockwise", action: load)
            .buttonStyle(MediaButtonStyle(.secondary))
        }.subscriptionRow()
      } else {
        ProgressView("正在加载作品").frame(maxWidth: .infinity).subscriptionRow()
          .onAppear {
            // Returning from a sheet or a tab switch must not repeat a private request.
            if !requested { load() }
          }
      }
      if !message.isEmpty {
        Text(message).foregroundStyle(Color.subscriptionDetail)
          .subscriptionRow()
      }
      if !works.isEmpty {
        SubscriptionHeading(
          title: worksTitle,
          count: "共 \(works.count) " + (scope.kind == .series ? "季" : "部"))
        ForEach(works) { result in
          let key = library.key(for: result.show, kind: scope.kind)
          MediaSubscriptionResult(
            kind: scope.kind, show: result.show, existing: key.flatMap { library.data.shows[$0] },
            working: saving == result.id
          ) {
            if let key { manage(key) } else { save(result) }
          }.disabled(busy)
        }
      }
    }
    .privacySensitive(scope.kind == .avCode)
  }

  private func load() {
    requested = true
    lookup.select(person, scope: scope, service: service)
  }

  private var worksTitle: String {
    switch scope.kind {
    case .series: "参演剧集"
    case .movie: scope.role == .director ? "执导电影" : "参演电影"
    default: "已有作品"
    }
  }

  @ViewBuilder private var details: some View {
    let rule = scope.rule(for: person, in: library.data)
    PersonCover(
      person: person, scope: scope, rule: rule, canFollow: !works.isEmpty,
      following: following
    ) {
      guard !busy else { return }
      following = true
      submit("people", scope.follow(person))
    }
    if let rule {
      PersonRuleControls(rule: rule, service: service, refresh: refresh).subscriptionRow()
    }
    if works.isEmpty {
      Text("暂无可确认的相关作品").foregroundStyle(Color.subscriptionDetail).subscriptionRow()
    } else if rule == nil {
      Label(
        scope.kind == .series
          ? "新剧自动按季订阅，已有剧集可单独选季。"
          : "新收录的作品自动订阅，已有作品可单独添加。",
        systemImage: "info.circle"
      ).font(.footnote).foregroundStyle(Color.subscriptionDetail)
        .fixedSize(horizontal: false, vertical: true).subscriptionRow()
    }
  }

  private func save(_ result: SubscriptionCandidate) {
    guard !busy else { return }
    saving = result.id
    submit("save", .init(show: result.show))
  }

  private func submit(_ action: String, _ request: SubscriptionRequest) {
    message = ""
    Task {
      defer {
        following = false
        saving = nil
      }
      do {
        _ = try await service.send(action, request)
        await refresh()
      } catch { message = error.localizedDescription }
    }
  }
}
