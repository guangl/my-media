import Foundation
import MyMediaUI
import SwiftUI

struct SubscriptionSearch: View {
  @Environment(\.cinemaStyle) private var style
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
  #else
    private var compact: Bool { false }
  #endif
  let kind: SubscriptionKind
  let library: SubscriptionLibrary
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
  @State private var results = AirListings()
  @State private var message = ""
  @State private var searching = false
  @State private var saving: Int?
  private var calendar: Bool { kind == .anime && submitted.isEmpty }
  var body: some View {
    let schedule = self.schedule
    let entries = wall ? results.shows : results.on(schedule.weekday(selected))
    SubscriptionQueryBar(
      placeholder: "搜索" + kind.label, text: $query, searching: searching,
      canSubmit: true, submit: submit
    )
    .subscriptionRow(vertical: 10)
    .task(id: "\(submitted)|\(seasonKey ?? 0)|\(schedule.number(0))") { await search(submitted) }
    .task {
      while !Task.isCancelled {
        let current = Date()
        if !AirSchedule.clock.isDate(now, equalTo: current, toGranularity: .minute) {
          now = current
        }
        try? await Task.sleep(for: .seconds(15))
      }
    }
    if calendar {
      AirPicker(
        schedule: schedule, listings: results, season: $season, wall: $wall, selected: $selected
      )
      .subscriptionRow()
      if !searching && !entries.isEmpty {
        let progress = AirProgress(entries, today: selected == 0, clock: schedule.time)
        HStack(alignment: .firstTextBaseline) {
          Text(wall ? "季度新番" : selected == 0 && season == 0 ? "今日放送" : "放送安排")
            .font(.title2.bold()).accessibilityAddTraits(.isHeader)
          Spacer()
          Text("\(entries.count) 部" + (wall || season != 0 ? "" : " · 北京时间 " + schedule.time))
            .font(.caption).monospacedDigit().foregroundStyle(Color.subscriptionDetail)
        }.padding(.top, 8).subscriptionRow()
        if !wall {
          ForEach(entries, id: \.bgm) { show in
            airing(show, next: season == 0 && progress.next?.bgm == show.bgm)
              .subscriptionRow(vertical: 4)
          }
        }
      }
    } else if kind == .anime {
      Button("返回日历") {
        query = ""
        submitted = ""
      }.buttonStyle(MediaButtonStyle(.inline)).subscriptionRow()
    }
    if !message.isEmpty {
      MediaNotice(message, .error).subscriptionRow()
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
    if calendar && wall {
      let spacing = CGFloat(style.spacing)
      LazyVGrid(
        columns: PosterLayout().columns(
          grid: true, spacing: spacing, themeWidth: style.posterWidth, compact: compact),
        spacing: spacing
      ) {
        ForEach(entries, id: \.bgm) { show in
          poster(show)
        }
      }.subscriptionRow()
    } else if !calendar {
      ForEach(results.shows, id: \.bgm) { show in row(show).subscriptionRow() }
    }
  }

  private func airing(_ show: SubscriptionShow, next: Bool) -> some View {
    let key = subscriptionKey(show)
    let existing = key.flatMap { library.data.shows[$0] }
    let accent = MediaPalette.link(custom, scheme: scheme)
    return HStack(spacing: 12) {
      VStack(spacing: 4) {
        Text(show.airTime ?? "待定").font(.headline.monospacedDigit())
        if next { Text("下一部").font(.caption2.bold()) }
      }.frame(minWidth: 48).foregroundStyle(next ? accent : Color.subscriptionDetail)
      SubscriptionThumbnail(
        url: SubscriptionThumbnail.trustedURL(show.image, kind: show.kind), symbol: kind.symbol)
      VStack(alignment: .leading, spacing: 6) {
        Text(show.displayTitle).font(.headline).lineLimit(2)
        Text(
          (show.episode.map { "第 \($0) 集" } ?? (show.total > 0 ? "共 \(show.total) 集" : "集数待定"))
            + (existing == nil ? "" : existing?.enabled == false ? " · 已暂停" : " · 已订阅")
        )
        .font(.caption).foregroundStyle(Color.subscriptionDetail)
      }.frame(maxWidth: .infinity, alignment: .leading)
      Button {
        subscribe(show)
      } label: {
        if saving == show.bgm {
          MediaLoading()
        } else {
          Image(systemName: existing == nil ? "plus" : "checkmark")
        }
      }.buttonStyle(MediaButtonStyle(existing == nil ? .secondary : .icon))
        .disabled(saving != nil)
        .accessibilityLabel((existing == nil ? "订阅 " : "取消订阅 ") + show.displayTitle)
        .help(existing == nil ? "订阅" : "取消订阅")
    }.mediaCard()
  }

  private func posterImage(_ show: SubscriptionShow) -> some View {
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

  private func poster(_ show: SubscriptionShow) -> some View {
    let existing = subscriptionKey(show).flatMap { library.data.shows[$0] }
    let ink = existing == nil ? Color.white : MediaPalette.ink(for: custom, scheme: scheme)
    return Button {
      subscribe(show)
    } label: {
      VStack(alignment: .leading, spacing: 5) {
        ArtworkFrame(aspect: PosterLayout.aspect, radius: CGFloat(style.radius)) {
          posterImage(show)
        }
        .overlay(alignment: .topLeading) {
          Text(
            (wall && (1...7).contains(show.day)
              ? AirSchedule.weekdayLabel(show.day) + " " : "") + (show.airTime ?? "待公布")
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
        Text(show.displayTitle).font(.subheadline).lineLimit(2)
        Text(
          (show.episode.map { "第\($0)集" } ?? (show.total > 0 ? "共\(show.total)集" : "集数待定"))
            + (existing?.enabled == false ? " · 已暂停" : "")
        ).font(.caption).foregroundStyle(.secondary)
      }.frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }.buttonStyle(MediaCardButtonStyle()).disabled(saving != nil)
      .accessibilityHint(existing == nil ? "订阅" : "取消订阅")
  }

  @ViewBuilder private func row(_ show: SubscriptionShow) -> some View {
    let existing = subscriptionKey(show)
    HStack {
      Button {
        subscribe(show)
      } label: {
        HStack {
          SubscriptionThumbnail(url: URL(string: show.image ?? ""), symbol: kind.symbol)
          Text(show.displayTitle).lineLimit(2)
          Spacer()
        }.contentShape(Rectangle())
      }.buttonStyle(MediaCardButtonStyle()).disabled(saving != nil)
      if existing != nil {
        Button("取消订阅") { subscribe(show) }.buttonStyle(MediaButtonStyle(.inline)).disabled(
          saving != nil)
      } else if saving == show.bgm {
        MediaLoading()
      } else {
        Button("订阅 " + show.displayTitle, systemImage: "plus.circle") { subscribe(show) }
          .font(.title3).buttonStyle(MediaButtonStyle(.icon)).disabled(saving != nil)
      }
    }
  }
  private func submit() { submitted = query.trimmingCharacters(in: .whitespacesAndNewlines) }
  private func search(_ text: String) async {
    guard kind == .anime || !text.isEmpty else { return }
    searching = true
    results = AirListings()
    message = ""
    defer { if !Task.isCancelled { searching = false } }
    do {
      let listings = try await service.discover(
        .init(kind: kind.rawValue, query: text, season: seasonKey))
      try Task.checkCancellation()
      results = listings
    } catch { if !Task.isCancelled { message = error.localizedDescription } }
  }
  private func subscriptionKey(_ show: SubscriptionShow) -> String? {
    library.key(for: show, kind: kind)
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
