import Foundation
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

enum SubscriptionPage: Equatable {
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

  var back: SubscriptionPage {
    if case .search = self { return .add }
    return .subscriptions
  }
}

struct SubscriptionContent: View {
  let service: SubscriptionService
  @State var page: SubscriptionPage = .subscriptions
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
    NavigationStack {
      List {
        if let library {
          let data = library.data
          Text(data.preview ? "验收副本 · 仅模拟匹配" : data.live ? "自动调度中" : "调度已暂停")
            .font(.caption).foregroundStyle(.secondary)
          switch page {
          case .subscriptions:
            subscriptions(library)
          case .add:
            AddSubscription(data: data) { page = .search($0) }
          case .search(let kind):
            if kind.usesMediaSearch {
              VideoSubscriptionBrowser(
                kind: kind, library: library, service: service,
                refresh: { await reload() }, manage: { key in open(key, in: library) }
              ).id(kind)
            } else {
              SubscriptionSearch(
                kind: kind, library: library, service: service,
                refresh: { await reload() })
            }
          case .downloads:
            Section("qBittorrent") {
              if let downloader = data.downloader, downloader.connected {
                Text("已连接 " + (downloader.version ?? ""))
                Text("共 \(downloader.total ?? 0) 个任务 · 下载中 \(downloader.downloading ?? 0) 个").font(
                  .caption)
              } else {
                Text(data.downloader == nil ? "未配置" : "连接失败")
              }
              if data.preview {
                Text("验收模式仅查看下载器状态，不会提交或更改任务。").font(.caption).foregroundStyle(.secondary)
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
        }
        if loading { ProgressView() }
        if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
      }
      .navigationTitle(page.title)
      .toolbar {
        if page == .subscriptions {
          Button("添加订阅", systemImage: "plus") { page = .add }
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
            Button("下载任务") { page = .downloads }
            Button("刷新") { perform("state") }
          }
        } else {
          Button(page.back == .add ? "返回类型" : "返回订阅", systemImage: "chevron.left") {
            page = page.back
          }
        }
      }
      .task { await reload() }
      .refreshable { await reload() }

      .sheet(item: $editor) { item in
        SubscriptionEditor(service: service, key: item.id, show: item.show, hint: item.hint) {
          editor = nil
          page = .subscriptions
          perform("state")
        }
      }
    }
  }

  @ViewBuilder private func subscriptions(_ library: SubscriptionLibrary) -> some View {
    PersonRuleList(rules: library.data.visiblePeople, service: service, refresh: { await reload() })
    TextField("搜索订阅作品", text: $filter).autocorrectionDisabled().privacySensitive()
    let visible = library.matching(type: kind, status: status, text: filter)
    if visible.isEmpty { Text("暂无匹配的订阅").foregroundStyle(.secondary) }
    ForEach(visible) { item in
      Button {
        open(item.id, in: library)
      } label: {
        HStack(spacing: 12) {
          SubscriptionThumbnail(
            url: item.thumbnail, symbol: item.privateItem ? "lock.fill" : "photo")
          VStack(alignment: .leading, spacing: 5) {
            Text(item.title).font(.headline).lineLimit(2).privacySensitive(item.privateItem)
            Text(
              item.typeName + " · " + item.progress
                + (item.updated > 0
                  ? " · "
                    + Date(timeIntervalSince1970: item.updated).formatted(.dateTime.month().day())
                  : "")
            ).font(.caption).foregroundStyle(.secondary)
          }
          Spacer()
          Text(item.status).font(.caption.weight(.medium))
            .foregroundStyle(
              item.status == "异常" || item.status == "待补齐" ? Color.orange : Color.secondary
            )
            .fixedSize(horizontal: true, vertical: false)
          Image(systemName: "chevron.right").font(.caption).foregroundStyle(.secondary)
        }.contentShape(Rectangle())
      }.buttonStyle(.plain)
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
      if case .search(let selected) = page, !next.data.kinds.contains(selected.rawValue) {
        page = .add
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
        if !show.detail.isEmpty { Text(show.detail).font(.caption).foregroundStyle(.secondary) }
      }
      if let hint {
        Text(hint).font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
          .privacySensitive(show.kind == SubscriptionKind.avCode.rawValue)
      }
      if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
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
  var body: some View {
    let choices = data.choices
    let active = choices.filter { data.kinds.contains($0.rawValue) }
    let inactive = choices.filter { !data.kinds.contains($0.rawValue) }
    Section("选择媒体类型") {
      if !active.isEmpty {
        ViewThatFits(in: .horizontal) {
          HStack(spacing: 12) { buttons(active) }
          LazyVGrid(
            columns: [GridItem(.adaptive(minimum: 126, maximum: 280), spacing: 12)], spacing: 12
          ) { buttons(active) }
        }.padding(.vertical, 8)
      }
      if !inactive.isEmpty {
        Text("暂未接入 · " + inactive.map(\.label).joined(separator: "、"))
          .font(.caption).foregroundStyle(.secondary)
      }
    }
  }

  private func buttons(_ choices: [SubscriptionKind]) -> some View {
    ForEach(choices, id: \.self) { option in
      Button {
        choose(option)
      } label: {
        VStack(spacing: 7) {
          Image(systemName: option.symbol).font(.title).foregroundStyle(Color.accentColor)
            .frame(height: 32)
          Text(option.label).font(.headline)
          Text(option.hint(people: data.people != nil)).font(.caption).foregroundStyle(.secondary)
        }
        .frame(minWidth: 126, maxWidth: .infinity, minHeight: 116)
        .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 12))
        .contentShape(Rectangle())
      }.buttonStyle(.plain)
    }
  }
}

extension SubscriptionKind {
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
