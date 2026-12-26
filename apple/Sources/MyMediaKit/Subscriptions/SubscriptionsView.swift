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
  case downloads

  var title: String {
    switch self {
    case .subscriptions: "订阅"
    case .add: "添加订阅"
    case .search(let kind): kind.label
    case .downloads: "下载任务"
    }
  }

}

struct SubscriptionContent: View {
  let service: SubscriptionService
  var page: SubscriptionPage = .subscriptions
  @State private var path: [SubscriptionPage] = []
  @Environment(\.colorScheme) private var scheme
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
    let hint: String?
  }

  var body: some View {
    NavigationStack(path: $path) {
      screen(page)
        .navigationDestination(for: SubscriptionPage.self) { screen($0) }
    }
    .task { await reload() }
    .sheet(item: $editor) { item in
      SubscriptionEditor(service: service, key: item.id, show: item.show, hint: item.hint) {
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
          manage: { key in open(key, in: library) }, message: message)
      } else {
        List {
          if let library { content(page, library: library) }
          if loading { ProgressView() }
          if !message.isEmpty { Text(message).foregroundStyle(Color.subscriptionDetail) }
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
            if let library {
              Picker("类型", selection: $kind) {
                Text("全部类型").tag("")
                ForEach(library.types, id: \.self) { Text($0).tag($0) }
              }
              Picker("状态", selection: $status) {
                Text("全部状态").tag("")
                ForEach(library.statuses, id: \.self) { Text($0).tag($0) }
              }
            }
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
      Label(
        data.preview ? "验收副本 · 仅模拟匹配" : data.live ? "自动调度中" : "调度已暂停",
        systemImage: data.preview
          ? "testtube.2" : data.live ? "clock.arrow.circlepath" : "pause.circle"
      )
      .font(.subheadline.weight(.medium))
      .foregroundStyle(
        data.live && !data.preview ? MediaPalette.tint(scheme) : Color.subscriptionDetail
      )
      .subscriptionRow(vertical: 10)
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
        Text(data.downloader == nil ? "未配置" : "连接失败")
      }
      if data.preview {
        Text("验收模式仅查看下载器状态，不会提交或更改任务。").font(.caption).foregroundStyle(
          Color.subscriptionDetail)
      }
    }
    if data.jobs.isEmpty { Text("暂无片屿订阅任务") }
    ForEach(data.jobs.values.sorted { $0.timestamp > $1.timestamp }, id: \.tag) { job in
      VStack(alignment: .leading) {
        Text(job.title).privacySensitive()
        ProgressView(value: job.progress)
        Text(job.error ?? job.state).font(.caption).privacySensitive(job.error != nil)
        if !["完成", "取消"].contains(job.state) {
          HStack {
            Button("暂停") { perform("stop", .init(tag: job.tag)) }
            Button("继续") { perform("startTask", .init(tag: job.tag)) }
            Button("重试整理") { perform("retry", .init(tag: job.tag)) }
          }.buttonStyle(.borderless)
        }
      }
    }
  }

  @ViewBuilder private func subscriptions(_ library: SubscriptionLibrary) -> some View {
    PersonRuleList(rules: library.data.visiblePeople, service: service, refresh: { await reload() })
    let visible = library.matching(type: kind, status: status, text: filter)
    SubscriptionHeading(title: "作品订阅", count: "共 \(visible.count) 项")
    SubscriptionQueryBar(placeholder: "搜索订阅作品", text: $filter).subscriptionRow()
    if visible.isEmpty {
      Text("暂无匹配的订阅").foregroundStyle(Color.subscriptionDetail).subscriptionRow()
    }
    ForEach(visible) { item in
      Button {
        open(item.id, in: library)
      } label: {
        HStack(spacing: 12) {
          let symbol = item.kind.flatMap(SubscriptionKind.init)?.symbol ?? "photo"
          SubscriptionThumbnail(
            url: item.thumbnail, symbol: item.privateItem ? "lock.fill" : symbol,
            show: library.data.shows[item.id])
          let layout =
            typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading))
            : AnyLayout(HStackLayout())
          layout {
            VStack(alignment: .leading, spacing: 5) {
              Text(item.title).font(.headline).lineLimit(typeSize.isAccessibilitySize ? nil : 2)
                .privacySensitive(item.privateItem)
              Text(
                item.typeName + " · " + item.progress
                  + (item.updated > 0
                    ? " · "
                      + Date(timeIntervalSince1970: item.updated).formatted(.dateTime.month().day())
                    : "")
              ).font(.caption).foregroundStyle(Color.subscriptionDetail)
            }.frame(maxWidth: .infinity, alignment: .leading)
            Text(item.status).font(.caption.weight(.medium))
              .foregroundStyle(
                item.status == "异常" || item.status == "待补齐"
                  ? Color.orange : Color.subscriptionDetail
              )
              .fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: true)
          }
          Image(systemName: "chevron.right").font(.caption).foregroundStyle(
            Color.subscriptionDetail)
        }.contentShape(Rectangle())
      }.buttonStyle(MediaCardButtonStyle()).subscriptionRow(vertical: 9)
    }
  }

  private func open(_ key: String, in library: SubscriptionLibrary) {
    if let show = library.data.shows[key] {
      editor = Selection(id: key, show: show, hint: library.hint(for: key))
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
      library = next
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
  var hint: String?
  let saved: () -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var message = ""
  @State private var working = false
  @State private var removing = false
  var body: some View {
    VStack(spacing: 20) {
      VStack(spacing: 6) {
        Text(show.displayTitle).font(.headline).multilineTextAlignment(.center)
          .privacySensitive(show.kind == SubscriptionKind.avCode.rawValue)
        if !show.detail.isEmpty {
          Text(show.detail).font(.caption).foregroundStyle(Color.subscriptionDetail)
        }
      }
      if let hint {
        Text(hint).font(.callout).foregroundStyle(Color.subscriptionDetail).multilineTextAlignment(
          .center
        )
        .privacySensitive(show.kind == SubscriptionKind.avCode.rawValue)
      }
      if !message.isEmpty { Text(message).foregroundStyle(Color.subscriptionDetail) }
      Button(show.enabled == true ? "暂停订阅" : "恢复订阅") { update(false) }
      Button("取消订阅", role: .destructive) { removing = true }
        .confirmationDialog("确认取消此订阅？", isPresented: $removing, titleVisibility: .visible) {
          Button("取消订阅", role: .destructive) { update(true) }
          Button("保留订阅", role: .cancel) {}
        }
      Button("关闭") { dismiss() }
    }.padding(28).disabled(working)
      #if os(iOS)
        .presentationDetents([.medium, .large])
      #else
        .frame(minWidth: 320)
      #endif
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

struct AddSubscription: View {
  let data: SubscriptionSnapshot
  let choose: (SubscriptionKind) -> Void
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.colorScheme) private var scheme
  var body: some View {
    let active = data.choices.filter { data.kinds.contains($0.rawValue) }
    let inactive = data.choices.filter { !data.kinds.contains($0.rawValue) }
    VStack(alignment: .leading, spacing: 8) {
      Text("选择媒体类型").font(.title.bold()).accessibilityAddTraits(.isHeader)
      Text(data.people == nil ? "搜索作品，跟进更新" : "按作品或人物订阅")
        .font(.subheadline).foregroundStyle(MediaPalette.accent)
    }
    .frame(maxWidth: .infinity, minHeight: 108, alignment: .leading)
    .padding(.trailing, typeSize >= .xxLarge ? 0 : 84)
    .padding(.horizontal, 20).padding(.vertical, 10)
    .foregroundStyle(.white)
    .background(SubscriptionLandscape())
    .clipShape(.rect(cornerRadius: 20))
    .subscriptionRow(vertical: 12)
    if !active.isEmpty {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 12) { choices(active) }
          .frame(minWidth: CGFloat(active.count) * (typeSize.isAccessibilitySize ? 312 : 160) - 12)
        LazyVGrid(
          columns: [
            GridItem(.adaptive(minimum: typeSize.isAccessibilitySize ? 300 : 148), spacing: 12)
          ],
          spacing: 12
        ) {
          choices(active)
        }
      }.subscriptionRow()
    }
    if !inactive.isEmpty {
      Text("暂未接入 · " + inactive.map(\.label).joined(separator: "、"))
        .font(.footnote).foregroundStyle(Color.subscriptionDetail).subscriptionRow(vertical: 12)
    }
  }

  private func choices(_ active: [SubscriptionKind]) -> some View {
    ForEach(active, id: \.self) { option in
      Button {
        choose(option)
      } label: {
        VStack(alignment: .leading, spacing: 6) {
          HStack {
            Image(systemName: option.symbol)
              .font(.system(size: 22, weight: .semibold)).foregroundStyle(option.color(scheme))
              .frame(width: 44, height: 44)
              .background(option.color(scheme).opacity(0.12), in: .rect(cornerRadius: 13))
              .accessibilityHidden(true)
            Spacer()
            Image(systemName: "chevron.right").font(.caption.bold())
              .foregroundStyle(Color.subscriptionDetail).accessibilityHidden(true)
          }.padding(.bottom, 6)
          Text(option.label).font(.headline)
          Text(option.hint(people: data.people != nil)).font(.subheadline).foregroundStyle(
            Color.subscriptionDetail)
        }.frame(maxWidth: .infinity, alignment: .leading).mediaCard()
      }.buttonStyle(MediaCardButtonStyle())
    }

  }
}

extension SubscriptionKind {
  fileprivate func color(_ scheme: ColorScheme) -> Color {
    switch self {
    case .anime: .pink
    case .movie: MediaPalette.tint(scheme)
    case .series: .blue
    case .avCode: .purple
    default: .secondary
    }
  }

  fileprivate func hint(people: Bool) -> String {
    switch self {
    case .anime: "放送日历"
    case .movie: people ? "片名、导演、演员" : "按片名搜索"
    case .series: people ? "剧名、演员" : "按季订阅"
    case .avCode: people ? "番号、女优" : "精确匹配"
    default: "搜索作品"
    }
  }
}
