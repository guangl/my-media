import Foundation
import MyMediaUI
import SwiftUI

struct SubscriptionsView: View {
  let service: SubscriptionService
  #if os(iOS)
    @Environment(\.scenePhase) private var phase
  #endif

  var body: some View {
    // A connection change must discard draft queries and service-specific keys.
    SubscriptionContent(service: service).id(service.address)
      #if os(iOS)
        .redacted(reason: phase == .active ? [] : .privacy)
      #endif
  }
}

extension SubscriptionsView {
  init(address: String) { self.init(service: SubscriptionService(address: address)) }
}

enum SubscriptionPage: Hashable {
  case subscriptions
  case add
  case search(SubscriptionKind)
  case person(PersonScope, SubscriptionPerson)
  case downloads

  var title: String {
    switch self {
    case .subscriptions: "订阅"
    case .add: "添加订阅"
    case .search(let kind): kind.label
    case .person: "人物作品"
    case .downloads: "下载任务"
    }
  }

}

struct SubscriptionContent: View {
  let service: SubscriptionService
  var page: SubscriptionPage = .subscriptions
  @State private var path: [SubscriptionPage] = []
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var library: SubscriptionLibrary?
  @State private var kind = ""
  @State private var status = ""
  @State private var filter = ""
  @State private var message = ""
  @State private var loading = false
  @State private var editor: Selection?
  private struct Selection: Identifiable {
    let id: String
    let show: SubscriptionShow
    let work: SubscriptionSnapshot.Item?
  }

  var body: some View {
    NavigationStack(path: $path) {
      screen(page)
        .navigationDestination(for: SubscriptionPage.self) { screen($0) }
    }
    .task { await reload() }
    .sheet(item: $editor) { item in
      SubscriptionEditor(service: service, key: item.id, show: item.show, work: item.work) {
        editor = nil
        path.removeAll()
        perform("state")
      }
    }
  }

  private func screen(_ page: SubscriptionPage) -> some View {
    Group {
      if case .search(let kind) = page, kind.usesMediaSearch, let library {
        VideoSubscriptionBrowser(
          kind: kind, library: library, service: service, refresh: { await reload() },
          manage: { key in open(key, in: library) }, message: message,
          openPerson: { path.append(.person($0, $1)) })
      } else {
        List {
          if let library { content(page, library: library) }
          if loading { MediaLoading() }
          if !message.isEmpty { MediaNotice(message, .error).subscriptionRow() }
        }
        .subscriptionList()
        .refreshable { await reload() }
      }
    }
    .navigationTitle(page.title)
    #if os(iOS)
      .navigationBarTitleDisplayMode(page == .subscriptions ? .large : .inline)
    #endif
    .toolbar {
      if page == .subscriptions {
        ToolbarItemGroup {
          Button("添加订阅", systemImage: "plus") { path.append(.add) }
          Menu("更多", systemImage: "ellipsis.circle") {
            Button("下载任务") { path.append(.downloads) }
            Button("刷新") { perform("state") }
          }
        }
      }
    }
  }

  @ViewBuilder private func content(_ page: SubscriptionPage, library: SubscriptionLibrary)
    -> some View
  {
    let data = library.data
    if data.preview || page == .subscriptions || page == .downloads
      || page == .search(.anime)
    {
      MediaNotice(
        data.preview ? "验收副本 · 仅模拟匹配" : data.live ? "自动调度中" : "调度已暂停",
        data.preview ? .info : data.live ? .success : .warning
      ).subscriptionRow(vertical: 10)
    }
    switch page {
    case .subscriptions:
      subscriptions(library)
    case .add:
      AddSubscription(data: data) { path.append(.search($0)) }
    case .search(let kind):
      SubscriptionSearch(
        kind: kind, library: library, service: service, refresh: { await reload() })
    case .downloads:
      downloads(data)
    case .person(let scope, let person):
      PersonWorks(
        scope: scope, person: person, library: library, service: service,
        refresh: { await reload() }, manage: { key in open(key, in: library) })

    }
  }

  @ViewBuilder private func downloads(_ data: SubscriptionSnapshot) -> some View {
    Section("qBittorrent") {
      if let downloader = data.downloader, downloader.connected {
        Text("已连接 " + (downloader.version ?? ""))
        Text("共 \(downloader.total ?? 0) 个任务 · 下载中 \(downloader.downloading ?? 0) 个")
          .font(
            .caption)
      } else {
        MediaNotice(
          data.downloader == nil ? "未配置" : "连接失败", data.downloader == nil ? .info : .error)
      }
      if data.preview {
        MediaNotice("验收模式仅查看下载器状态，不会提交或更改任务。")
      }
    }
    if data.jobs.isEmpty { MediaInlineState("暂无片屿订阅任务", icon: "arrow.down.circle") }
    ForEach(data.jobs.values.sorted { $0.timestamp > $1.timestamp }, id: \.tag) { job in
      VStack(alignment: .leading) {
        Text(job.title).privacySensitive()
        MediaProgress(job.progress, label: "下载进度")
        if let error = job.error, !error.isEmpty {
          MediaNotice(error, .error).privacySensitive()
        } else {
          Text(job.state).font(.caption)
        }
        if !["完成", "取消"].contains(job.state) {
          let layout =
            typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(spacing: 8))
          layout {
            Button("暂停") { perform("stop", .init(tag: job.tag)) }
            Button("继续") { perform("startTask", .init(tag: job.tag)) }
            Button("重试整理") { perform("retry", .init(tag: job.tag)) }
          }.buttonStyle(MediaButtonStyle(.secondary))
        }
      }
    }
  }

  @ViewBuilder private func subscriptions(_ library: SubscriptionLibrary) -> some View {
    PersonRuleList(rules: library.data.visiblePeople, service: service, refresh: { await reload() })
    let visible = library.matching(type: kind, status: status, text: filter)
    let total = library.data.items.count
    let filtered = !kind.isEmpty || !status.isEmpty || !filter.isEmpty
    SubscriptionHeading(
      title: "作品订阅", count: filtered ? "\(visible.count) / \(total) 项" : "共 \(total) 项")
    if total > 0 || filtered {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 12) {
          SubscriptionQueryBar(placeholder: "搜索订阅作品", text: $filter).frame(minWidth: 240)
          filters(library).fixedSize()
        }
        VStack(alignment: .leading, spacing: 8) {
          SubscriptionQueryBar(placeholder: "搜索订阅作品", text: $filter)
          filters(library)
        }
      }.subscriptionRow()
    }
    if visible.isEmpty {
      MediaInlineState(
        filtered ? "没有符合条件的订阅" : "暂无作品订阅，点右上角加号添加作品",
        icon: filtered ? "magnifyingglass" : "plus.circle"
      ).subscriptionRow()
    }
    ForEach(visible) { item in
      Button {
        open(item.id, in: library)
      } label: {
        SubscriptionWorkCard(item: item, show: library.data.shows[item.id]).mediaCard()
      }.buttonStyle(MediaCardButtonStyle()).subscriptionRow()
    }
  }

  private func filters(_ library: SubscriptionLibrary) -> some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading))
      : AnyLayout(HStackLayout(spacing: 8))
    return layout {
      filterMenu("类型", values: library.types, selection: $kind)
      filterMenu("状态", values: library.statuses, selection: $status)
      Button {
        kind = ""
        status = ""
        filter = ""
      } label: {
        Image(systemName: "arrow.counterclockwise").frame(width: 44, height: 44)
      }.buttonStyle(.plain).accessibilityLabel("清除筛选")
        .disabled(kind.isEmpty && status.isEmpty && filter.isEmpty)
    }
  }

  private func filterMenu(_ title: String, values: [String], selection: Binding<String>)
    -> some View
  {
    let all = "全部" + title
    let current = selection.wrappedValue.isEmpty ? all : selection.wrappedValue
    return Menu {
      Picker(title, selection: selection) {
        Text(all).tag("")
        ForEach(values, id: \.self) { Text($0).tag($0) }
      }.pickerStyle(.inline).labelsHidden()
    } label: {
      HStack(spacing: 8) {
        Text(current).foregroundStyle(.primary)
        Image(systemName: "chevron.down").font(.caption2.bold()).foregroundStyle(.secondary)
      }
      .padding(.horizontal, 10).padding(.vertical, 6)
      .frame(minWidth: 94, minHeight: MediaMetrics.height)
      .contentShape(Rectangle())
    }
    #if os(macOS)
      .menuStyle(.button)
    #endif
    .menuIndicator(.hidden).buttonStyle(.plain)
    .mediaFieldSurface(radius: 12)
    .accessibilityLabel(title).accessibilityValue(current)
  }

  private func open(_ key: String, in library: SubscriptionLibrary) {
    if let show = library.data.shows[key] {
      editor = Selection(id: key, show: show, work: library.data.items.first { $0.id == key })
    }
  }

  private func perform(_ action: String, _ request: SubscriptionRequest = .init()) {
    Task {
      loading = true
      defer { loading = false }
      do {
        if action != "state" { _ = try await service.send(action, request) }
        await reload()
      } catch { message = error.localizedDescription }
    }
  }
  private func reload() async {
    do {
      let next = try await service.library()
      try Task.checkCancellation()
      if !next.types.contains(kind) { kind = "" }
      if !next.statuses.contains(status) { status = "" }
      library = next
      if case .person(let scope, _) = path.last,
        next.data.people == nil || !next.data.kinds.contains(scope.kind.rawValue)
      {
        path.removeLast()
      }
      if case .search(let selected) = path.last, !next.data.kinds.contains(selected.rawValue) {
        path.removeLast()
      }
      message = ""
    } catch { if !Task.isCancelled { message = error.localizedDescription } }
  }
}

private struct SubscriptionEditor: View {
  let service: SubscriptionService
  let key: String
  let show: SubscriptionShow
  let work: SubscriptionSnapshot.Item?
  let saved: () -> Void
  @Environment(\.dismiss) private var dismiss
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var message = ""
  @State private var working = false
  @State private var removing = false

  var body: some View {
    #if os(macOS)
      panel.frame(width: 400).mediaPanelTheme()
    #else
      ScrollView {
        panel
      }.scrollBounceBehavior(.basedOnSize)
        .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.height(258), .large])
        .presentationDragIndicator(.visible)
    #endif
  }

  private var panel: some View {
    VStack(alignment: .leading, spacing: 18) {
      HStack(alignment: .top, spacing: 8) {
        if let work {
          SubscriptionWorkCard(item: work, show: show, expanded: true)
        } else {
          Text(show.displayTitle).font(.title2.bold())
            .privacySensitive(show.kind == SubscriptionKind.avCode.rawValue)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        Button("关闭", systemImage: "xmark") { dismiss() }
          .buttonStyle(MediaButtonStyle(.icon)).keyboardShortcut(.cancelAction)
      }
      if !show.detail.isEmpty {
        Text(show.detail).font(.callout).foregroundStyle(Color.subscriptionDetail)
      }
      if let hint = work?.hint, !hint.isEmpty {
        Text(hint).font(.callout).foregroundStyle(Color.subscriptionDetail)
          .privacySensitive(work?.privateItem == true)
      }
      if !message.isEmpty { MediaNotice(message, .error) }
      Divider()
      let layout =
        typeSize.isAccessibilitySize
        ? AnyLayout(VStackLayout(spacing: 10))
        : AnyLayout(HStackLayout(spacing: 12))
      layout {
        Button(role: .destructive) {
          removing = true
        } label: {
          Label("取消订阅", systemImage: "trash").frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.secondary))
          .confirmationDialog("确认取消此订阅？", isPresented: $removing, titleVisibility: .visible) {
            Button("取消订阅", role: .destructive) { update(true) }
            Button("保留订阅", role: .cancel) {}
          } message: {
            Text("已入库的文件会保留。")
          }
        Button {
          update(false)
        } label: {
          let enabled = show.enabled == true
          Label(enabled ? "暂停订阅" : "恢复订阅", systemImage: enabled ? "pause.fill" : "play.fill")
            .frame(maxWidth: .infinity)
        }.buttonStyle(MediaButtonStyle(.primary))
      }
    }.padding(22).disabled(working).interactiveDismissDisabled(working)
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
