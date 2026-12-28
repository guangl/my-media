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

  var searchOptions: [(PersonRole?, String)] {
    let title = kind == .avCode ? "番号" : kind == .series ? "剧名" : "片名"
    return [(nil, title)] + PersonRole.choices(for: kind).map { ($0, $0.label) }
  }

  var body: some View {
    Group {
      #if os(macOS)
        // An NSTextField inside an NSTableView cell can re-enter SwiftUI layout
        // when AppKit asks for accessibility children during setStringValue.
        VStack(spacing: 12) { content }
          .padding(.top, 10).padding(.horizontal, 16)
      #else
        List { content }
      #endif
    }
    .subscriptionList()
    .refreshable { await refresh() }
    .onDisappear { lookup.cancel() }
  }

  @ViewBuilder private var content: some View {
    if library.data.preview {
      MediaNotice("验收副本 · 仅模拟匹配").subscriptionRow()
    }
    if library.data.people != nil {
      MediaChoiceGroup("搜索方式", selection: $role, options: searchOptions)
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
    if !message.isEmpty { MediaNotice(message, .error).subscriptionRow() }
  }
}

/// On iOS the parent list scrolls the controls and results together.
struct SubscriptionSearchResults<Rows: View>: View {
  @ViewBuilder let rows: () -> Rows

  var body: some View {
    #if os(macOS)
      List { rows() }.subscriptionList()
        .padding(.horizontal, -16)
    #else
      rows()
    #endif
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
      SubscriptionSearchResults {
        if lookup.noMatches {
          MediaInlineState("没有找到匹配的人物", icon: "magnifyingglass").subscriptionRow()
        } else if !lookup.message.isEmpty {
          MediaNotice(lookup.message, .error).subscriptionRow()
        }
        matches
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
        Label("搜索会将姓名发送给\(source ?? "私密来源")。能访问服务器的用户都能查看订阅。", systemImage: "info.circle")
          .font(.footnote).foregroundStyle(Color.subscriptionDetail)
      } else if let source, !source.isEmpty {
        Text("人物资料来自 " + source).font(.footnote).foregroundStyle(Color.subscriptionDetail)
      }
      if text.isEmpty && lookup.matches.isEmpty {
        MediaEmptyState(
          "按" + scope.role.label + "订阅",
          systemImage: "person.crop.circle",
          description: Text("搜索姓名后，可选择已有作品或订阅新作。"))
      }
    }.subscriptionRow()
  }

  @ViewBuilder private var matches: some View {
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
  @State private var includeAll = false
  @State private var includeFC2 = false
  @State private var loadedFC2 = false
  private var prepare: Bool { scope.kind == .avCode && library.data.canPrepare == true }
  private var works: [SubscriptionCandidate] {
    scope.kind == .avCode
      ? lookup.visibleWorks(includeAll: includeAll, includeFC2: includeFC2) : lookup.works
  }
  @State private var message = ""
  @State private var following = false
  @State private var saving: SubscriptionID?

  private var busy: Bool { following || saving != nil }

  var body: some View {
    Group {
      if lookup.selected != nil {
        details
      } else if !lookup.message.isEmpty {
        MediaNotice(lookup.message, .error) {
          MediaRetry("重新加载", action: load)
        }.subscriptionRow()
      } else {
        MediaLoading("正在加载作品").frame(maxWidth: .infinity).subscriptionRow()
          .onAppear {
            // Returning from a sheet or a tab switch must not repeat a private request.
            if !requested { load() }
          }
      }
      if !message.isEmpty {
        MediaNotice(message, .error).subscriptionRow()
      }
      if !works.isEmpty {
        SubscriptionHeading(
          title: worksTitle,
          count: "共 \(works.count) " + (scope.kind == .series ? "季" : "部"))
        ForEach(works) { result in
          let key = library.key(for: result.show, kind: scope.kind)
          MediaSubscriptionResult(
            kind: scope.kind, show: result.show, existing: key.flatMap { library.data.shows[$0] },
            working: saving == result.id, service: service,
            canPrepare: library.data.canPrepare == true,
            credit: lookup.credits[result.id]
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
    loadedFC2 = includeFC2
    lookup.select(person, scope: scope, service: service, prepare: prepare, includeFC2: includeFC2)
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
      person: person, scope: scope, rule: rule,
      canFollow: lookup.works.contains { includeFC2 || !$0.show.isFC2Credit }
        && (scope.kind != .avCode || prepare || includeAll),
      following: following
    ) {
      guard !busy else { return }
      following = true
      var request = scope.follow(person, includeFC2: includeFC2)
      if prepare { request.creditFilter = includeAll ? "all" : "solo" }
      submit("people", request)
    }
    if let rule {
      PersonRuleControls(rule: rule, service: service, refresh: refresh).subscriptionRow()
    }
    if scope.kind == .avCode {
      MediaChoiceGroup(
        "作品范围", selection: $includeAll,
        options: [(false, "单体"), (true, "全部（含多人和合集）")]
      ).subscriptionRow()
      Toggle("包含 FC2", isOn: $includeFC2)
        .disabled(busy)
        .onChange(of: includeFC2) {
          if includeFC2 && !loadedFC2 {
            lookup.cancel()
            load()
          }
        }
        .subscriptionRow()
      if includeFC2 {
        MediaNotice("FC2 条目来自资料站，无法确认是否为本人出演。人数不明的条目仅在“全部”中显示。").subscriptionRow()
      }
      if let rule {
        Text(
          (rule.creditFilter == "solo" ? "仅订阅单体新作" : "含多人和合集")
            + (rule.includeFC2 == true ? " · 包含 FC2" : " · 排除 FC2")
        )
        .font(.footnote).subscriptionRow()
      } else if !prepare {
        MediaNotice("未启用资料预取，无法确认出演人数。选择“全部”可按番号查看。").subscriptionRow()
      } else {
        MediaNotice(includeAll ? "订阅新作将包含多人和合集。" : "订阅新作仅自动添加已确认的单体作品。").subscriptionRow()
      }
      if lookup.pending != nil {
        MediaLoading("正在核对资料 \(lookup.credits.count) / \(lookup.works.count)").subscriptionRow()
      } else if works.isEmpty {
        MediaInlineState(includeAll ? "暂无作品" : "暂无已确认的单体作品，可切换到全部查看。", icon: "film")
          .subscriptionRow()
      }
    } else if works.isEmpty {
      MediaInlineState("暂无可确认的相关作品", icon: "film").subscriptionRow()
    } else if rule == nil {
      MediaNotice(
        scope.kind == .series
          ? "新剧自动按季订阅，已有剧集可单独选季。"
          : "新收录的作品自动订阅，已有作品可单独添加。"
      ).subscriptionRow()
    }
  }

  private func save(_ result: SubscriptionCandidate) {
    guard !busy else { return }
    saving = result.id
    var show = result.show
    if let credit = lookup.credits[result.id], credit.upcoming != nil {
      show.releaseDate = credit.date
    }
    submit("save", .init(show: show))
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
