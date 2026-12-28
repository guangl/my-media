import SwiftUI

struct VideoSubscriptionBrowser: View {
  let kind: SubscriptionKind
  let library: SubscriptionLibrary
  let service: SubscriptionService
  let refresh: () async -> Void
  let manage: (String) -> Void
  @State private var role: PersonRole?

  var body: some View {
    if library.data.people != nil {
      Picker("搜索方式", selection: $role) {
        Text(kind == .avCode ? "番号" : kind == .series ? "剧名" : "片名").tag(PersonRole?.none)
        ForEach(PersonRole.choices(for: kind), id: \.self) { option in
          Text(option.label).tag(Optional(option))
        }
      }.pickerStyle(.segmented)
    }
    if library.data.people != nil, let role, let scope = PersonScope(kind: kind, role: role) {
      PersonSubscriptionSearch(
        scope: scope, library: library, service: service, refresh: refresh, manage: manage
      ).id(role)
    } else {
      MediaSubscriptionSearch(
        kind: kind, library: library, service: service, refresh: refresh, manage: manage)
    }
  }
}

struct PersonSubscriptionSearch: View {
  let scope: PersonScope
  let library: SubscriptionLibrary
  let service: SubscriptionService
  let refresh: () async -> Void
  let manage: (String) -> Void
  @State private var text = ""
  @State private var lookup = PersonLookup()
  @State private var following = false
  @State private var saving: SubscriptionID?

  private var busy: Bool { following || saving != nil || lookup.pending != nil }

  var body: some View {
    Group {
      if let person = lookup.selected {
        Button("返回人物列表", systemImage: "chevron.left") { lookup.back() }.disabled(busy)
        details(person)
      } else {
        search
      }
      if !lookup.message.isEmpty { Text(lookup.message).foregroundStyle(.secondary) }
      if lookup.selected != nil, !lookup.works.isEmpty {
        Section("已有作品") {
          ForEach(lookup.works) { result in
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
    }
    .privacySensitive(scope.kind == .avCode)
  }

  @ViewBuilder private var search: some View {
    Section {
      HStack(spacing: 10) {
        Image(systemName: scope.kind == .avCode ? "lock.fill" : "magnifyingglass")
          .foregroundStyle(.secondary).accessibilityHidden(true)
        TextField(scope.role.label + "姓名", text: $text)
          .autocorrectionDisabled().submitLabel(.search).onSubmit(submit)
          .onChange(of: text) { lookup.reset() }
        if busy {
          ProgressView().controlSize(.small).accessibilityLabel("查询中")
        } else {
          Button("搜索", action: submit).buttonStyle(.borderedProminent)
            .disabled(scope.search(text) == nil)
        }
      }.onDisappear { lookup.cancel() }
    } footer: {
      let source = library.data.sources?[scope.kind.rawValue]?.components(separatedBy: " · ").first
      if scope.kind == .avCode {
        Label("搜索会将姓名发送给\(source ?? "私密来源")。能访问服务器的用户都能查看订阅。", systemImage: "lock.shield")
          .font(.caption).foregroundStyle(.secondary)
      } else if let source, !source.isEmpty {
        Text("人物资料来自 " + source).font(.caption).foregroundStyle(.secondary)
      }
    }
    if !lookup.matches.isEmpty {
      Section("选择" + scope.role.label + "查看作品") {
        ForEach(lookup.matches) { person in
          Button {
            lookup.select(person, scope: scope, service: service)
          } label: {
            HStack {
              PersonLabel(person: person)
              Spacer()
              if let rule = scope.rule(for: person, in: library.data) {
                Text(rule.enabled ? "已订阅" : "已暂停").font(.caption).fixedSize()
              }
              Image(systemName: "chevron.right").font(.caption).foregroundStyle(.secondary)
            }.contentShape(Rectangle())
          }.buttonStyle(.plain).disabled(busy)
        }
      }
    }
  }

  private func details(_ person: SubscriptionPerson) -> some View {
    Section {
      let rule = scope.rule(for: person, in: library.data)
      HStack {
        PersonLabel(person: person)
        Spacer(minLength: 8)
        if following {
          ProgressView().controlSize(.small).accessibilityLabel("正在订阅")
        } else if rule == nil, !lookup.works.isEmpty {
          Button("订阅新作") {
            following = true
            submit("people", scope.follow(person))
          }.buttonStyle(.borderedProminent).fixedSize().disabled(busy)
        }
      }
      if let rule { PersonRuleControls(rule: rule, service: service, refresh: refresh) }
      if lookup.works.isEmpty { Text("暂无可确认的相关作品").foregroundStyle(.secondary) }
    } footer: {
      if !lookup.works.isEmpty {
        Text(
          scope.kind == .series
            ? "订阅后，来源新收录的参演剧集会按季加入订阅。已有剧集可逐季订阅。"
            : "订阅后，来源新收录的作品会自动加入订阅。已有作品可单独订阅。"
        ).font(.caption)
      }
    }
  }

  private func submit() {
    lookup.search(text, scope: scope, service: service)
  }

  private func save(_ result: SubscriptionCandidate) {
    guard !busy else { return }
    saving = result.id
    submit("save", .init(show: result.show))
  }

  private func submit(_ action: String, _ request: SubscriptionRequest) {
    lookup.message = ""
    Task {
      defer {
        following = false
        saving = nil
      }
      do {
        _ = try await service.send(action, request)
        await refresh()
      } catch { lookup.message = error.localizedDescription }
    }
  }
}

private struct PersonLabel: View {
  let person: SubscriptionPerson

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(person.name).font(.headline)
      if !person.hint.isEmpty { Text(person.hint).font(.subheadline).lineLimit(2) }
      Text(person.ref).font(.caption).foregroundStyle(.secondary)
    }
  }
}
