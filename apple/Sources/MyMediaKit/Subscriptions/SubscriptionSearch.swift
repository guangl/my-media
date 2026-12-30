import Foundation
import MyMediaUI
import SwiftUI

struct SubscriptionSearch: View {
  @Environment(\.cinemaStyle) private var style
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  let kind: SubscriptionKind
  let library: SubscriptionLibrary
  let service: SubscriptionService
  let refresh: () async -> Void
  let manage: (String) -> Void
  let serviceMessage: String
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
  @State private var results = AirListings()
  @State private var searchError = ""
  @State private var saveError = ""
  @State private var reload = 0
  @State private var searching = false
  @State private var saving: Int?
  private var calendar: Bool { kind == .anime && submitted.isEmpty }
  var body: some View {
    List {
      if library.data.preview {
        MediaNotice("验收副本 · 仅模拟匹配", .info).subscriptionRow(vertical: 10)
      } else if !library.data.live && kind == .anime {
        MediaNotice("调度已暂停", .warning).subscriptionRow(vertical: 10)
      }
      listings
      if !serviceMessage.isEmpty { MediaNotice(serviceMessage, .error).subscriptionRow() }
    }.subscriptionList().refreshable {
      if calendar && !searching { reload += 1 }
      await refresh()
    }
    .task(id: "\(submitted)|\(seasonKey ?? 0)|\(schedule.number(0))|\(reload)") {
      await search(submitted)
    }
    .task {
      while !Task.isCancelled {
        let current = Date()
        if !AirSchedule.clock.isDate(now, equalTo: current, toGranularity: .minute) {
          now = current
        }
        try? await Task.sleep(for: .seconds(15))
      }
    }
  }

  @ViewBuilder private var listings: some View {
    let schedule = self.schedule
    let entries = wall ? results.shows : results.on(schedule.weekday(selected))
    SubscriptionQueryBar(
      placeholder: "搜索" + kind.label, text: $query, searching: searching,
      canSubmit: true, submit: submit
    )
    .subscriptionRow(vertical: 10)
    if calendar {
      AirPicker(
        schedule: schedule, listings: results, season: $season, wall: $wall, selected: $selected
      )
      .subscriptionRow()
      if !searching && !entries.isEmpty {
        let today = !wall && selected == 0 && season == 0
        let progress = AirProgress(entries, today: today, clock: schedule.time)
        HStack(alignment: .firstTextBaseline) {
          Text(wall ? "季度新番" : selected == 0 && season == 0 ? "今日放送" : "放送安排")
            .font(.title2.bold()).accessibilityAddTraits(.isHeader)
          Spacer()
          Text("\(entries.count) 部" + (wall || season != 0 ? "" : " · 北京时间 " + schedule.time))
            .font(.caption).monospacedDigit().foregroundStyle(Color.subscriptionDetail)
        }.padding(.top, 8).subscriptionRow()
        let ordered = today ? progress.upcomingFirst(entries) : entries
        SubscriptionPosterGrid(items: ordered, id: \.bgm) { show in
          poster(
            show, next: today && progress.next?.bgm == show.bgm,
            aired: today && (show.airTime ?? "99") <= schedule.time)
        }
      }
    } else if kind == .anime {
      Button("返回日历") {
        query = ""
        submitted = ""
      }.buttonStyle(MediaButtonStyle(.inline)).subscriptionRow()
    }
    if !searchError.isEmpty {
      MediaNotice(searchError, .error) {
        MediaRetry("重新加载") { reload += 1 }
      }.subscriptionRow()
    } else if !saveError.isEmpty {
      MediaNotice(saveError, .error).subscriptionRow()
    } else if !searching && (calendar ? entries.isEmpty : results.shows.isEmpty) {
      VStack(spacing: 10) {
        Image(systemName: calendar ? "calendar" : "magnifyingglass")
          .font(.largeTitle).foregroundStyle(.secondary).accessibilityHidden(true)
        Text(calendar ? (wall ? "本季暂无番剧" : "当天暂无放送安排") : "没有匹配的作品").font(.headline)
        if calendar && !wall {
          Button("查看季度海报墙") { wall = true }.buttonStyle(MediaButtonStyle(.secondary))
        }
      }.frame(maxWidth: .infinity).padding(.vertical, 36).subscriptionRow()
    }
    if !calendar {
      ForEach(results.shows, id: \.bgm) { show in row(show).subscriptionRow() }
    }
  }

  private func poster(_ show: SubscriptionShow, next: Bool, aired: Bool) -> some View {
    let existing = subscriptionKey(show).flatMap { library.data.shows[$0] }
    let ink = existing == nil ? Color.white : MediaPalette.ink(for: custom, scheme: scheme)
    return Button {
      subscribe(show)
    } label: {
      VStack(alignment: .leading, spacing: 5) {
        ArtworkFrame(aspect: PosterLayout.aspect, radius: CGFloat(style.radius)) {
          SubscriptionPosterImage(
            title: show.displayTitle,
            original: show.poster.flatMap { $0.isEmpty ? nil : URL(string: $0) },
            preview: show.image.flatMap { URL(string: $0) })
        }
        .overlay(alignment: .topTrailing) {
          Group {
            if saving == show.bgm {
              MediaLoading().tint(ink)
            } else {
              Image(
                systemName: existing == nil
                  ? "plus"
                  : existing?.enabled == false ? "pause.fill" : "checkmark"
              ).font(.headline)
            }
          }.frame(width: 34, height: 34).foregroundStyle(ink).background(
            existing == nil ? Color.black.opacity(0.7) : MediaPalette.fill(custom, scheme: scheme),
            in: Circle()
          ).padding(7)
        }
        let day = wall && (1...7).contains(show.day) ? AirSchedule.weekdayLabel(show.day) + " " : ""
        let prefix = next ? "下一部 " : aired ? "已播 " : day
        Text(prefix + (show.airTime ?? "时间待定"))
          .font(.subheadline.weight(.semibold).monospacedDigit())
          .foregroundStyle(
            next ? MediaPalette.link(custom, scheme: scheme) : aired ? Color.secondary : .primary
          )
          .padding(.top, 3)
        Text(show.displayTitle).font(.headline).lineLimit(2).fixedSize(
          horizontal: false, vertical: true)
        Text(
          (show.episode.map { "第 \($0) 集" } ?? (show.total > 0 ? "共 \(show.total) 集" : "集数待定"))
            + (existing == nil ? "" : existing?.enabled == false ? " · 已暂停" : " · 已订阅")
        ).font(.caption).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.8)
      }.frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
    .buttonStyle(MediaCardButtonStyle(labelProvidesFeedback: true))
    .disabled(saving != nil)
    .accessibilityHint(existing == nil ? "订阅" : "管理订阅")
  }

  @ViewBuilder private func row(_ show: SubscriptionShow) -> some View {
    let existing = subscriptionKey(show)
    HStack {
      Button {
        subscribe(show)
      } label: {
        HStack {
          SubscriptionThumbnail(url: URL(string: show.image ?? ""), symbol: kind.symbol, show: show)
          Text(show.displayTitle).lineLimit(2)
          Spacer()
        }.contentShape(Rectangle())
      }.buttonStyle(MediaCardButtonStyle()).disabled(saving != nil)
      if existing != nil {
        Button("管理订阅") { subscribe(show) }.buttonStyle(MediaButtonStyle(.inline)).disabled(
          saving != nil)
      } else if saving == show.bgm {
        MediaLoading()
      } else {
        Button("订阅 " + show.displayTitle, systemImage: "plus.circle") { subscribe(show) }
          .font(.title3).buttonStyle(MediaButtonStyle(.icon)).disabled(saving != nil)
      }
    }
  }
  private func submit() {
    let text = query.trimmingCharacters(in: .whitespacesAndNewlines)
    if text == submitted { reload += 1 }
    submitted = text
  }
  private func search(_ text: String) async {
    guard kind == .anime || !text.isEmpty else { return }
    searching = true
    results = AirListings()
    searchError = ""
    saveError = ""
    defer { if !Task.isCancelled { searching = false } }
    do {
      let listings = try await service.discover(
        .init(kind: kind.rawValue, query: text, season: seasonKey))
      try Task.checkCancellation()
      results = listings
    } catch {
      guard !Task.isCancelled else { return }
      if let error = error as? URLError,
        [.networkConnectionLost, .cannotConnectToHost, .notConnectedToInternet, .timedOut]
          .contains(error.code)
      {
        searchError = "暂时无法连接片屿服务器，请稍后重试。"
      } else {
        searchError = error.localizedDescription
      }
    }
  }
  private func subscriptionKey(_ show: SubscriptionShow) -> String? {
    library.key(for: show, kind: kind)
  }
  private func subscribe(_ show: SubscriptionShow) {
    if let key = subscriptionKey(show) {
      manage(key)
      return
    }
    saving = show.bgm
    saveError = ""
    Task {
      defer { saving = nil }
      do {
        _ = try await service.send("save", .init(show: show))
        await refresh()
      } catch { saveError = error.localizedDescription }
    }
  }
}
