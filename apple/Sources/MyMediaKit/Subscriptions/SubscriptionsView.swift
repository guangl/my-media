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
  case novels
  case add
  case search(SubscriptionKind)
  case person(PersonScope, SubscriptionPerson)

  var title: String {
    switch self {
    case .subscriptions: "订阅"
    case .novels: "小说订阅"
    case .add: "添加订阅"
    case .search(let kind): kind.label
    case .person: "人物作品"
    }
  }
}

struct SubscriptionContent: View {
  let service: SubscriptionService
  var page: SubscriptionPage = .subscriptions
  @State private var path: [SubscriptionPage] = []
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var library: SubscriptionLibrary?
  @State private var selecting = false
  @State private var selected: Set<String> = []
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
        .navigationDestination(for: SubscriptionPage.self) { screen($0).mediaDestination() }
    }
    .task {
      await reload()
      while !Task.isCancelled && page == .subscriptions {
        let downloading = library?.data.items.contains { $0.status == "下载中" } == true
        do { try await Task.sleep(for: .seconds(downloading ? 10 : 30)) } catch { return }
        if path.isEmpty && !loading && editor == nil { await reload() }
      }
    }
    .mediaSheet(item: $editor) { item in
      SubscriptionEditor(
        service: service, key: item.id, show: item.show, work: item.work,
        canPrepare: library?.data.canPrepare == true,
        live: library?.data.live == true && library?.data.preview == false
      ) {
        editor = nil
        path.removeAll()
        perform("state")
      }
    }
  }

  private func screen(_ page: SubscriptionPage) -> some View {
    Group {
      if page == .novels {
        NovelShelf(model: NovelShelfModel(service: service))
      } else if case .search(let kind) = page, kind.usesMediaSearch, let library {
        VideoSubscriptionBrowser(
          kind: kind, library: library, service: service, refresh: { await reload() },
          manage: { key in open(key, in: library) }, message: message,
          openPerson: { path.append(.person($0, $1)) })
      } else if case .search(let kind) = page, let library {
        SubscriptionSearch(
          kind: kind, library: library, service: service, refresh: { await reload() },
          manage: { open($0, in: library) }, serviceMessage: message)
      } else {
        List {
          if page == .subscriptions {
            Button {
              path.append(.novels)
            } label: {
              HStack {
                Label("小说订阅", systemImage: "books.vertical")
                Spacer()
                Image(systemName: "chevron.right").foregroundStyle(.secondary)
              }.contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .subscriptionRow(vertical: 12, limit: 1296)
          }
          if let library { content(page, library: library) }
          if loading { MediaLoading() }
          if !message.isEmpty { MediaNotice(message, .error).subscriptionRow() }
        }
        .subscriptionList(limit: page == .subscriptions ? 1296 : 960)
        .refreshable { await reload() }
      }
    }
    .navigationTitle(page == .subscriptions ? "" : page.title)
    #if os(iOS)
      .navigationBarTitleDisplayMode(.inline)
    #endif
    .toolbar {
      if page == .subscriptions {
        ToolbarItem {
          Button("刷新", systemImage: "arrow.clockwise") { perform("state") }.disabled(loading)
        }
      }
    }
  }

  @ViewBuilder private func content(_ page: SubscriptionPage, library: SubscriptionLibrary)
    -> some View
  {
    let data = library.data
    if data.preview && page != .subscriptions {
      MediaNotice("验收副本 · 仅模拟匹配", .info).subscriptionRow(vertical: 10)
    }
    switch page {
    case .subscriptions:
      subscriptions(library)
    case .add:
      AddSubscription(data: data) { path.append(.search($0)) }
    case .search, .novels: EmptyView()
    case .person(let scope, let person):
      PersonWorks(
        scope: scope, person: person, library: library, service: service,
        refresh: { await reload() }, manage: { key in open(key, in: library) })

    }
  }

  private func overview(_ data: SubscriptionSnapshot) -> some View {
    let live = data.live && !data.preview
    let enabled = data.items.filter { data.shows[$0.id]?.enabled == true }.count
    return ViewThatFits(in: .horizontal) {
      HStack {
        title(live, preview: data.preview, enabled: enabled).fixedSize(
          horizontal: true, vertical: false)
        Spacer(minLength: 16)
        controls.fixedSize()
      }
      VStack(alignment: .leading, spacing: 14) {
        title(live, preview: data.preview, enabled: enabled)
        controls
      }
    }.subscriptionRow(vertical: 16, limit: 1296)
  }

  private func title(_ live: Bool, preview: Bool, enabled: Int) -> some View {
    VStack(alignment: .leading, spacing: 10) {
      Text("订阅").font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
      HStack(spacing: 10) {
        HStack(spacing: 6) {
          Circle().frame(width: 7, height: 7)
          Text(preview ? "验收副本 · 仅模拟匹配" : live ? "自动调度中" : "调度已暂停")
        }.foregroundStyle(live ? Color.mint : Color.orange)
        Text("\(enabled) 部作品已启用").foregroundStyle(Color.subscriptionDetail)
      }.font(.subheadline)
    }
  }

  private var controls: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 10))
    return layout {
      Button(selecting ? "取消" : "批量管理", systemImage: selecting ? "xmark" : "checklist") {
        selected.removeAll()
        selecting.toggle()
      }.buttonStyle(MediaButtonStyle(.secondary))
      if !selecting {
        Button("添加订阅", systemImage: "plus") { path.append(.add) }
          .buttonStyle(MediaButtonStyle(.primary))
      }
    }.labelStyle(.titleAndIcon)
  }

  private func batch(_ visible: [SubscriptionSnapshot.Item]) -> some View {
    let keys = Set(visible.map(\.id))
    let checked = keys.isSubset(of: selected)
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 10))
    return layout {
      Button(checked ? "取消全选" : "全选") { selected = checked ? [] : keys }.disabled(keys.isEmpty)
      Text("已选 \(selected.count) 项").font(.caption).foregroundStyle(.secondary)
      Spacer(minLength: 0)
      Button("暂停") { toggleSelection(false) }.disabled(selected.isEmpty)
      Button("恢复") { toggleSelection(true) }.disabled(selected.isEmpty)
    }.buttonStyle(MediaButtonStyle(.secondary)).disabled(loading).subscriptionRow(limit: 1296)
  }

  private func toggleSelection(_ enabled: Bool) {
    guard !selected.isEmpty else { return }
    perform("toggle", .init(keys: selected.sorted(), enabled: enabled))
  }
}

extension SubscriptionContent {
  @ViewBuilder private func subscriptions(_ library: SubscriptionLibrary) -> some View {
    overview(library.data)
    if let count = library.data.pendingMigration, count > 0 {
      MediaNotice("\(count) 项旧订阅已暂停并保留待迁移。请在电影中按片名或人物重新搜索，核对后再订阅。").subscriptionRow()
    }
    PersonRuleList(rules: library.data.visiblePeople, service: service, refresh: { await reload() })
    let visible = library.matching(type: kind, status: status, text: filter)
    let total = library.data.items.count
    let filtered = !kind.isEmpty || !status.isEmpty || !filter.isEmpty
    let missing = library.data.items.filter { $0.status == "待补齐" }.count
    let heading =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 10))
    heading {
      Text("作品订阅").font(.title3.bold()).accessibilityAddTraits(.isHeader)
      Text(filtered ? "\(visible.count) / \(total) 项" : "\(total) 项")
        .font(.subheadline).foregroundStyle(Color.subscriptionDetail)
      Spacer(minLength: 0)
      if !filtered && !selecting && missing > 0 {
        Button("补齐全部（\(missing)）") { perform("backfill", .init(all: true)) }
          .buttonStyle(MediaButtonStyle(.secondary))
          .disabled(!library.data.live || library.data.preview || loading)
      }
    }.subscriptionRow(limit: 1296)
    if total > 0 || filtered {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 12) {
          SubscriptionQueryBar(placeholder: "搜索订阅作品", text: $filter).frame(minWidth: 240)
          filters(library, width: 200).fixedSize()
        }
        VStack(alignment: .leading, spacing: 8) {
          SubscriptionQueryBar(placeholder: "搜索订阅作品", text: $filter)
          filters(library)
        }
      }.subscriptionRow(limit: 1296)
        .onChange(of: visible.map(\.id)) { selected.formIntersection(visible.map(\.id)) }
    }
    if selecting { batch(visible) }
    posters(visible, in: library, filtered: filtered)
  }

  @ViewBuilder private func posters(
    _ visible: [SubscriptionSnapshot.Item], in library: SubscriptionLibrary, filtered: Bool
  ) -> some View {
    if visible.isEmpty {
      MediaInlineState(
        filtered ? "没有符合条件的订阅" : "暂无作品订阅，点「添加订阅」选择作品",
        icon: filtered ? "magnifyingglass" : "plus.circle"
      ).subscriptionRow()
    } else {
      SubscriptionPosterGrid(items: visible, id: \.id, horizontalCards: true) { item in
        Button {
          if selecting {
            if !selected.insert(item.id).inserted { selected.remove(item.id) }
          } else {
            open(item.id, in: library)
          }
        } label: {
          SubscriptionPoster(
            item: item, address: service.address, show: library.data.shows[item.id],
            transfer: library.transfers[item.id],
            selected: selected.contains(item.id), selecting: selecting)
        }.buttonStyle(MediaCardButtonStyle())
      }
    }
  }

  private func filters(_ library: SubscriptionLibrary, width: CGFloat = 94) -> some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading))
      : AnyLayout(HStackLayout(spacing: 8))
    return layout {
      filterMenu("类型", values: library.types, selection: $kind, width: width)
      filterMenu("状态", values: library.statuses, selection: $status, width: width)
      if !kind.isEmpty || !status.isEmpty || !filter.isEmpty {
        Button {
          kind = ""
          status = ""
          filter = ""
        } label: {
          Image(systemName: "arrow.counterclockwise").frame(width: 44, height: 44)
        }.buttonStyle(.plain).accessibilityLabel("清除筛选")
      }
    }
  }

  private func filterMenu(
    _ title: String, values: [String], selection: Binding<String>, width: CGFloat
  )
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
        Text(current).foregroundStyle(.primary).frame(minWidth: width - 42, alignment: .leading)
        Image(systemName: "chevron.down").font(.caption2.bold()).foregroundStyle(.secondary)
      }
      .padding(.horizontal, 10).padding(.vertical, 6)
      .frame(minWidth: width, minHeight: MediaMetrics.height)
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
        if action == "toggle" {
          selected.removeAll()
          selecting = false
        }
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
