import Foundation
import MyMediaTransport
import MyMediaUI
import SwiftUI

struct SubscriptionShow: Codable, Sendable {
  var kind: String?
  var title: String
  var originalTitle: String?
  var image: String?
  var poster: String?
  var bgm: Int
  var airTime: String?
  var episode: Int?
  var day: Int
  var total: Int
  var enabled: Bool?

  var displayTitle: String {
    title.replacingOccurrences(
      of: #"(?<=\S)(?:\s*[（(]\d{4}[）)]|\s*\[tmdbid=\d+\])+$"#, with: "", options: .regularExpression
    )
  }
}

private struct SubscriptionSnapshot: Decodable {
  struct Info: Decodable {
    let have: [Int]?
    let gaps: [Int]?
    let errors: [String]?
  }
  struct Job: Decodable {
    let title: String
    let state: String
    let progress: Double
    let tag: String
    let error: String?
    let at: Double
  }
  struct Item: Decodable, Identifiable {
    let id: String
    let title: String
    let image: String
    let typeName: String
    let status: String
    let progress: String
    let updated: Double
  }
  let kinds: [String]
  let items: [Item]
  let shows: [String: SubscriptionShow]
  let status: [String: Info]
  let jobs: [String: Job]
  struct Downloader: Decodable {
    let connected: Bool
    let version: String?
    let total: Int?
    let downloading: Int?
  }
  let downloader: Downloader?
  let preview: Bool
  let live: Bool
  let interval: Int?
  struct PersonalFeed: Decodable {
    let connected: Bool
    let matched: Int?
    let added: Int?
    let error: String?
  }
  let anibt: PersonalFeed?
}

private struct SubscriptionRequest: Encodable {
  var kind: String?
  var q: String?
  var season: Int?
  var key: String?
  var show: SubscriptionShow?
  var keys: [String]?
  var enabled: Bool?
  var tag: String?
  var link: String?
  var disconnect: Bool?
  var minutes: Int?
}

private struct SubscriptionService {
  let address: String
  func send(_ action: String, _ body: SubscriptionRequest = SubscriptionRequest()) async throws
    -> Data
  {
    guard let url = URL(string: address)?.appending(path: "api/subscriptions/" + action) else {
      throw URLError(.badURL)
    }
    var request = URLRequest(url: url, timeoutInterval: 180)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.httpBody = try JSONEncoder().encode(body)
    let result: (Data, URLResponse)
    if ["state", "discover", "preview"].contains(action) {
      result = try await PendingReads.shared.data(for: request)
    } else {
      result = try await URLSession.shared.data(for: request)
    }
    guard (result.1 as? HTTPURLResponse)?.statusCode == 200 else {
      let reason = try? JSONDecoder().decode([String: String].self, from: result.0)
      throw NSError(
        domain: "Subscription", code: 1,
        userInfo: [
          NSLocalizedDescriptionKey: reason?["detail"] ?? "订阅服务不可用"
        ])
    }
    return result.0
  }
}

struct SubscriptionsView: View {
  let address: String
  @State private var data: SubscriptionSnapshot?
  @State private var tab = 0
  @State private var adding: SubscriptionKind?
  @State private var kind = ""
  @State private var status = ""
  @State private var filter = ""
  @State private var message = ""
  @State private var loading = false
  @State private var editor: Selection?
  private var service: SubscriptionService { SubscriptionService(address: address) }
  private struct Selection: Identifiable {
    let id: String
    let show: SubscriptionShow
  }

  var body: some View {
    NavigationStack {
      List {
        if let data {
          Text(data.preview ? "验收副本 · 仅模拟匹配" : data.live ? "自动调度中" : "调度已暂停")
            .font(.caption).foregroundStyle(.secondary)
          if tab == 0 { subscriptions(data) }
          if tab == 1 {
            if let adding {
              SubscriptionSearch(
                kind: adding, data: data, service: service,
                refresh: { await reload() })
            } else {
              AddSubscription(data: data) { adding = $0 }
            }
          }
          if tab == 2 {
            Section("qBittorrent") {
              if let qb = data.downloader, qb.connected {
                Text("已连接 " + (qb.version ?? ""))
                Text("共 \(qb.total ?? 0) 个任务 · 下载中 \(qb.downloading ?? 0) 个").font(.caption)
              } else {
                Text(data.downloader == nil ? "未配置" : "连接失败")
              }
              if data.preview {
                Text("验收模式仅查看下载器状态，不会提交或更改任务。").font(.caption).foregroundStyle(.secondary)
              }
            }
            if data.jobs.isEmpty { Text("暂无片屿订阅任务") }
            ForEach(data.jobs.values.sorted { $0.at > $1.at }, id: \.tag) { job in
              VStack(alignment: .leading) {
                Text(job.title)
                ProgressView(value: job.progress)
                Text(job.error ?? job.state).font(.caption)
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
      .navigationTitle(adding?.label ?? ["订阅", "添加订阅", "下载任务"][tab])
      .toolbar {
        if tab == 0 {
          Button("添加订阅", systemImage: "plus") { tab = 1 }
          Menu("更多", systemImage: "ellipsis.circle") {
            if let data {
              Picker("类型", selection: $kind) {
                Text("全部类型").tag("")
                ForEach(Set(data.items.map(\.typeName)).sorted(), id: \.self) { Text($0).tag($0) }
              }
              Picker("状态", selection: $status) {
                Text("全部状态").tag("")
                ForEach(Set(data.items.map(\.status)).sorted(), id: \.self) { Text($0).tag($0) }
              }
            }
            Button("下载任务") { tab = 2 }
            Button("刷新") { perform("state") }
          }
        } else {
          Button(adding == nil ? "返回订阅" : "返回类型", systemImage: "chevron.left") {
            if adding != nil { adding = nil } else { tab = 0 }
          }
        }
      }
      .task { await reload() }
      .refreshable { await reload() }

      .sheet(item: $editor) { item in
        SubscriptionEditor(service: service, key: item.id, show: item.show) {
          editor = nil
          adding = nil
          tab = 0
          perform("state")
        }
      }
    }
  }

  @ViewBuilder private func subscriptions(_ data: SubscriptionSnapshot) -> some View {
    TextField("搜索订阅作品", text: $filter)
    let visible = data.items.filter {
      (kind.isEmpty || $0.typeName == kind) && (status.isEmpty || $0.status == status)
        && (filter.isEmpty || $0.title.localizedCaseInsensitiveContains(filter))
    }
    if visible.isEmpty { Text("暂无匹配的订阅").foregroundStyle(.secondary) }
    ForEach(visible) { item in
      Button {
        if let show = data.shows[item.id] { editor = Selection(id: item.id, show: show) }
      } label: {
        HStack(spacing: 12) {
          AsyncImage(
            url: (item.image.hasPrefix("https://lain.bgm.tv/")
              || item.image.hasPrefix("https://r2.anibt.net/")) ? URL(string: item.image) : nil
          ) { image in
            image.resizable().scaledToFill()
          } placeholder: {
            Image(systemName: "photo").foregroundStyle(.secondary)
          }
          .frame(width: 38, height: 52).clipShape(RoundedRectangle(cornerRadius: 6))
          VStack(alignment: .leading, spacing: 5) {
            Text(item.title).font(.headline).lineLimit(2)
            Text(
              item.typeName + " · " + item.progress
                + (item.updated > 0
                  ? " · "
                    + Date(timeIntervalSince1970: item.updated).formatted(.dateTime.month().day())
                  : "")
            ).font(.caption).foregroundStyle(.secondary)
          }
          Spacer()
          Text(item.status).font(.caption).foregroundStyle(.secondary)
          Image(systemName: "chevron.right").font(.caption).foregroundStyle(.secondary)
        }.contentShape(Rectangle())
      }.buttonStyle(.plain)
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
      data = try JSONDecoder().decode(SubscriptionSnapshot.self, from: await service.send("state"))
      message = ""
    } catch { message = error.localizedDescription }
  }
}

private struct SubscriptionEditor: View {
  let service: SubscriptionService
  let key: String
  let show: SubscriptionShow
  let saved: () -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var message = ""
  @State private var working = false
  var body: some View {
    VStack(spacing: 20) {
      Text(show.displayTitle).font(.headline)
      if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
      Button(show.enabled == true ? "暂停订阅" : "恢复订阅") { update(false) }
      Button("取消订阅", role: .destructive) { update(true) }
      Button("关闭") { dismiss() }
    }.padding(28).disabled(working)
      #if os(iOS)
        .presentationDetents([.medium])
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

enum SubscriptionKind: String, CaseIterable {
  case anime, movie, series, novel, comic, music
  var label: String {
    switch self {
    case .anime: "番剧"
    case .movie: "电影"
    case .series: "电视剧"
    case .novel: "小说"
    case .comic: "漫画"
    case .music: "音乐"
    }
  }
}

extension SubscriptionKind {
  var symbol: String {
    switch self {
    case .anime: "film.stack"
    case .movie: "film"
    case .series: "tv"
    case .novel: "book"
    case .comic: "books.vertical"
    case .music: "music.note"
    }
  }
}

private struct AddSubscription: View {
  let data: SubscriptionSnapshot
  let choose: (SubscriptionKind) -> Void
  var body: some View {
    Section("选择媒体类型") {
      LazyVGrid(
        columns: [GridItem(.adaptive(minimum: 126, maximum: 280), spacing: 12)], spacing: 12
      ) {
        ForEach(SubscriptionKind.allCases, id: \.self) { option in
          let available = data.kinds.contains(option.rawValue)
          Button {
            choose(option)
          } label: {
            VStack(spacing: 7) {
              Image(systemName: option.symbol).font(.title).foregroundStyle(
                available ? Color.accentColor : .secondary)
              Text(option.label).font(.headline)
              Text(available ? " " : "暂未接入").font(.caption).foregroundStyle(.secondary)
            }.frame(maxWidth: .infinity, minHeight: 116)
              .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 12))
          }.buttonStyle(.plain).disabled(!available)
        }
      }.padding(.vertical, 8)
    }
  }
}

struct AirSchedule {
  static let clock: Calendar = {
    var c = Calendar(identifier: .gregorian)
    c.timeZone = TimeZone(secondsFromGMT: 28800)!
    return c
  }()
  let now: Date
  var quarter: Int {
    Self.clock.component(.year, from: now) * 4 + (Self.clock.component(.month, from: now) - 1) / 3
  }
  func label(_ offset: Int) -> String {
    let key = quarter + offset
    return "\(key/4) " + ["冬", "春", "夏", "秋"][key % 4] + "季"
  }
  func date(_ offset: Int) -> Date { now.addingTimeInterval(Double(offset) * 86400) }
  func weekday(_ offset: Int) -> Int {
    (Self.clock.component(.weekday, from: date(offset)) + 5) % 7 + 1
  }
  func number(_ offset: Int) -> String {
    String(format: "%02d", Self.clock.component(.day, from: date(offset)))
  }
  var time: String {
    String(
      format: "%02d:%02d", Self.clock.component(.hour, from: now),
      Self.clock.component(.minute, from: now))
  }
}

private struct AirPicker: View {
  let schedule: AirSchedule
  let shows: [SubscriptionShow]
  @Binding var season: Int
  @Binding var wall: Bool
  @Binding var selected: Int
  private func choose(_ offset: Int) {
    season = offset
    selected = 0
  }
  var body: some View {
    VStack(spacing: 12) {
      HStack {
        Button("上一季", systemImage: "chevron.left") { choose(season - 1) }.labelStyle(.iconOnly)
          .disabled(season == -1)
        Menu {
          ForEach(-1...1, id: \.self) { n in
            Button(schedule.label(n) + " · " + ["上一季", "当季", "下一季"][n + 1]) { choose(n) }
          }
        } label: {
          Label(schedule.label(season), systemImage: "calendar")
        }
        Button("下一季", systemImage: "chevron.right") { choose(season + 1) }.labelStyle(.iconOnly)
          .disabled(season == 1)
        Spacer()
        Picker(
          "视图",
          selection: Binding(
            get: { wall },
            set: {
              wall = $0

            })
        ) {
          Text("时间表").tag(false)
          Text("海报墙").tag(true)
        }.labelsHidden().pickerStyle(.segmented).frame(maxWidth: 150)
      }.buttonStyle(.borderless).font(.subheadline)
      if !wall {
        HStack(spacing: 4) {
          ForEach(0..<7, id: \.self) { n in
            let day = schedule.weekday(n)
            Button {
              selected = n
            } label: {
              VStack(spacing: 4) {
                Text(n == 0 && season == 0 ? "今天" : "周" + String(Array("一二三四五六日")[day - 1])).font(
                  .caption)
                if season == 0 { Text(schedule.number(n)).font(.headline.monospacedDigit()) }
                Text("\(shows.filter{$0.day==day}.count)部").font(.caption2)
              }.frame(maxWidth: .infinity).padding(.vertical, 8)
                .foregroundStyle(n == selected ? Color.accentColor : Color.secondary)
                .background(
                  n == selected ? Color.accentColor.opacity(0.14) : Color.secondary.opacity(0.06),
                  in: RoundedRectangle(cornerRadius: 8))
            }.buttonStyle(.plain)
          }
        }
      }
    }
  }
}

private struct SubscriptionSearch: View {
  @Environment(\.cinemaStyle) private var style
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
  #else
    private var compact: Bool { false }
  #endif
  let kind: SubscriptionKind
  let data: SubscriptionSnapshot
  let service: SubscriptionService
  let refresh: () async -> Void
  @State private var query = ""
  @State private var submitted = ""
  @State private var now = Date()
  @State private var selected = 0
  @State private var season = 0
  @State private var wall = false
  private var schedule: AirSchedule { AirSchedule(now: now) }
  private var seasonKey: Int? {
    calendar && (wall || season != 0) ? schedule.quarter + season : nil
  }
  private var entries: [SubscriptionShow] {
    wall
      ? results
      : results.filter { $0.day == schedule.weekday(selected) }.sorted {
        ($0.airTime ?? "99") < ($1.airTime ?? "99")
      }
  }
  @State private var results: [SubscriptionShow] = []
  @State private var message = ""
  @State private var searching = false
  @State private var saving: Int?
  private var calendar: Bool { kind == .anime && submitted.isEmpty }
  var body: some View {
    HStack {
      TextField("搜索" + kind.label, text: $query).onSubmit { submit() }
      Button("搜索") { submit() }.buttonStyle(.borderless)
    }.task(id: "\(submitted)|\(seasonKey ?? 0)|\(schedule.number(0))") { await search(submitted) }
      .task {
        while !Task.isCancelled {
          now = Date()
          try? await Task.sleep(for: .seconds(15))
        }
      }
    if calendar {
      AirPicker(
        schedule: schedule, shows: results, season: $season, wall: $wall, selected: $selected)
      if !wall && !searching && season == 0 {
        let timed = entries.filter { $0.airTime != nil }
        let future = timed.filter { selected != 0 || ($0.airTime ?? "") > schedule.time }
        VStack(alignment: .leading, spacing: 6) {
          HStack {
            Text(selected == 0 ? "今日放送" : "放送安排").font(.headline)
            Spacer()
            Text("\(entries.count) 部 · 北京时间 " + schedule.time).font(.caption).foregroundStyle(
              .secondary)
          }
          if !timed.isEmpty {
            ProgressView(value: Double(timed.count - future.count), total: Double(timed.count))
            Text(
              "已播 \(timed.count-future.count) · 待播 \(future.count) · 时间未定 \(entries.count-timed.count)"
            ).font(.caption).foregroundStyle(.secondary)
          }
          if let next = future.first {
            HStack {
              Text("下一部  " + (next.airTime ?? "") + "  " + next.displayTitle).font(.subheadline)
                .lineLimit(1)
              Spacer()
              Button(subscriptionKey(next) == nil ? "订阅" : "取消订阅") { subscribe(next) }.buttonStyle(
                .borderless
              ).disabled(saving != nil)
            }
          }
        }
      }
    } else if kind == .anime {
      Button("返回日历") {
        query = ""
        submitted = ""
      }
    }
    if searching { ProgressView() }
    if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
    if calendar {
      let spacing = CGFloat(style.spacing)
      LazyVGrid(
        columns: PosterLayout().columns(
          grid: true, spacing: spacing, themeWidth: style.posterWidth, compact: compact),
        spacing: spacing
      ) {
        ForEach(entries, id: \.bgm) { show in
          poster(show)
        }
      }.padding(.vertical, 6).listRowSeparator(.hidden)
    } else {
      ForEach(results, id: \.bgm) { show in row(show) }
    }
  }

  private func poster(_ show: SubscriptionShow) -> some View {
    let existing = data.shows.values.first { $0.kind == kind.rawValue && $0.bgm == show.bgm }
    return Button {
      subscribe(show)
    } label: {
      VStack(alignment: .leading, spacing: 5) {
        ArtworkFrame(aspect: PosterLayout.aspect, radius: CGFloat(style.radius)) {
          GeometryReader { box in
            let original = show.poster.flatMap { $0.isEmpty ? nil : URL(string: $0) }
            let preview = show.image.flatMap { URL(string: $0) }
            MediaArtwork(url: original ?? preview, pixels: 960) { phase in
              if let image = phase.image {
                image.resizable().scaledToFill()
              } else if phase.error != nil, let preview, original != nil, preview != original {
                MediaArtwork(url: preview, pixels: 480) { fallback in
                  if let image = fallback.image {
                    image.resizable().scaledToFill()
                  } else {
                    Image(systemName: kind.symbol).foregroundStyle(.secondary)
                  }
                }
              } else {
                Image(systemName: kind.symbol).foregroundStyle(.secondary)
              }
            }.frame(width: box.size.width, height: box.size.height)
          }
        }
        .overlay(alignment: .topLeading) {
          Text(
            (wall && (1...7).contains(show.day)
              ? "周" + String(Array("一二三四五六日")[show.day - 1]) + " " : "") + (show.airTime ?? "待公布")
          ).font(.caption.bold().monospacedDigit()).padding(
            .horizontal, 7
          ).padding(.vertical, 4)
            .foregroundStyle(.white).background(
              .black.opacity(0.8), in: RoundedRectangle(cornerRadius: 7)
            )

            .padding(7)
        }
        .overlay(alignment: .topTrailing) {
          Group {
            if saving == show.bgm {
              ProgressView().tint(.white)
            } else {
              Image(
                systemName: existing == nil
                  ? "plus"
                  : existing?.enabled == false ? "pause.fill" : "checkmark"
              ).font(.headline)
            }
          }.frame(width: 34, height: 34).foregroundStyle(.white).background(
            existing == nil ? Color.black.opacity(0.7) : Color.accentColor,
            in: Circle()
          ).padding(7)
        }
        Text(show.displayTitle).font(.subheadline).lineLimit(2)
        Text(
          (show.episode.map { "第\($0)集" } ?? (show.total > 0 ? "共\(show.total)集" : "集数待定"))
            + (existing?.enabled == false ? " · 已暂停" : "")
        ).font(.caption).foregroundStyle(.secondary)
      }.frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }.buttonStyle(.plain).disabled(saving != nil).accessibilityHint(existing == nil ? "订阅" : "取消订阅")
  }

  @ViewBuilder private func row(_ show: SubscriptionShow) -> some View {
    let existing = data.shows.values.first { $0.kind == kind.rawValue && $0.bgm == show.bgm }
    HStack {
      Button {
        subscribe(show)
      } label: {
        HStack {
          AsyncImage(url: URL(string: show.image ?? "")) { image in
            image.resizable().scaledToFill()
          } placeholder: {
            Image(systemName: kind.symbol)
          }
          .frame(width: 38, height: 52).clipShape(RoundedRectangle(cornerRadius: 6))
          Text(show.displayTitle).lineLimit(2)
          Spacer()
        }.contentShape(Rectangle())
      }.buttonStyle(.plain).disabled(saving != nil)
      if existing != nil {
        Button("取消订阅") { subscribe(show) }.buttonStyle(.borderless).disabled(saving != nil)
      } else if saving == show.bgm {
        ProgressView()
      } else {
        Button("订阅 " + show.displayTitle, systemImage: "plus.circle") { subscribe(show) }
          .labelStyle(.iconOnly).font(.title3).buttonStyle(.borderless).disabled(saving != nil)
      }
    }
  }
  private func submit() { submitted = query.trimmingCharacters(in: .whitespacesAndNewlines) }
  private func search(_ q: String) async {
    guard kind == .anime || !q.isEmpty else { return }
    searching = true
    results = []
    message = ""
    defer { if !Task.isCancelled { searching = false } }
    do {
      let bytes = try await service.send(
        "discover", .init(kind: kind.rawValue, q: q, season: seasonKey))
      try Task.checkCancellation()
      results = try JSONDecoder().decode([SubscriptionShow].self, from: bytes)
      if results.isEmpty { message = "没有匹配的作品" }
    } catch { if !Task.isCancelled { message = error.localizedDescription } }
  }
  private func subscriptionKey(_ show: SubscriptionShow) -> String? {
    data.shows.first { $0.value.kind == kind.rawValue && $0.value.bgm == show.bgm }?.key
  }
  private func subscribe(_ show: SubscriptionShow) {
    let key = subscriptionKey(show)
    saving = show.bgm
    message = ""
    Task {
      defer { saving = nil }
      do {
        if let key {
          _ = try await service.send("delete", .init(key: key))
        } else {
          _ = try await service.send("save", .init(show: show))
        }
        await refresh()
      } catch { message = error.localizedDescription }
    }
  }
}

struct SubscriptionSettings: View {
  let address: String
  @State private var data: SubscriptionSnapshot?
  @State private var personalLink = ""
  @State private var minutes = 15
  @State private var loading = false
  @State private var message = ""
  var body: some View {
    Group {
      if let data {
        if let current = data.interval {
          Section("检查间隔") {
            Stepper("每 \(minutes) 分钟检查一次", value: $minutes, in: 1...1440)
            Button("保存") { perform("interval", .init(minutes: minutes)) }.disabled(
              minutes == current)
          }
        }
        if let feed = data.anibt {
          Section("AniBT 个人订阅") {
            Text("从 AniBT「我的订阅」复制个人 RSS 链接。同步最近发布的番剧，保留已有订阅。断开后暂停从这里导入的作品。").font(.caption)
            if let error = feed.error { Text(error).foregroundStyle(.red) }
            if feed.connected {
              Text(
                "已连接 · 匹配 " + String(feed.matched ?? 0) + " 部 · 新增 " + String(feed.added ?? 0)
                  + " 部")
            }
            SecureField(feed.connected ? "粘贴新链接可更换" : "个人 RSS 链接", text: $personalLink)
            Button(feed.connected ? (personalLink.isEmpty ? "立即同步" : "更新并同步") : "连接并同步") {
              perform("anibt", .init(link: personalLink.isEmpty ? nil : personalLink))
              personalLink = ""
            }.disabled(!feed.connected && personalLink.isEmpty)
            if feed.connected {
              Button("断开", role: .destructive) {
                personalLink = ""
                perform("anibt", .init(disconnect: true))
              }
            }
          }.disabled(loading).onDisappear { personalLink = "" }
        }

      }
      if loading { ProgressView() }
      if !message.isEmpty {
        Text(message).foregroundStyle(.secondary)
        Button("重新加载") { perform("state") }
      }
    }.disabled(loading).task(id: address) { await update("state", .init()) }
  }
  private func perform(_ action: String, _ request: SubscriptionRequest = .init()) {
    Task { await update(action, request) }
  }
  private func update(_ action: String, _ request: SubscriptionRequest) async {
    let service = SubscriptionService(address: address)
    loading = true
    defer { loading = false }
    do {
      if action != "state" { _ = try await service.send(action, request) }
      let snapshot = try JSONDecoder().decode(
        SubscriptionSnapshot.self, from: await service.send("state"))
      data = snapshot
      minutes = snapshot.interval ?? 15
      message = ""
    } catch { message = error.localizedDescription }
  }
}
