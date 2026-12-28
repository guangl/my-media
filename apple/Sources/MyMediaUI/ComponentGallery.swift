import Foundation
import SwiftUI

package struct ComponentGallery: View {
  @Environment(\.colorScheme) private var systemScheme
  @State private var playback = GalleryPlayback()
  @State private var appearance = MediaAppearance.system
  @State private var amount = 10
  @State private var playlistName = ""
  @State private var saved = false
  @State private var disabled = false
  @State private var liked = false
  @State private var loading = false
  @State private var pageState = GalleryState.empty
  @State private var offset = 0
  @State private var selection = "电影"
  @Environment(\.mediaTint) private var custom

  package init() {}

  package var body: some View {
    let scheme = appearance.scheme ?? systemScheme
    let accent = MediaPalette.fill(custom, scheme: scheme)
    ScrollView {
      VStack(alignment: .leading, spacing: 22) {
        MediaAppearancePicker("预览外观", selection: $appearance)
        section("数值调节") { GalleryCaptions() }
        section("搜索与筛选") { GallerySearch() }
        section("操作反馈") { GalleryNotices() }
        section("单选与多选") { GalleryOptions() }
        VStack(alignment: .leading, spacing: 8) {
          MediaHeading("播放器")
          GalleryPlayer(playback: playback)
          Text("轻点选集、倍速或定时按钮预览菜单。这里的操作只影响预览。")
            .font(.footnote).foregroundStyle(.secondary)
        }
        section("按钮与设置") {
          TextField("播放列表名称", text: $playlistName)
            .mediaField().disabled(disabled)
            .onChange(of: playlistName) { saved = false }
            .onSubmit { saved = true }
          buttons
          Divider()
          MediaAmount("快进时长", $amount, 1...120, "秒", [5, 10, 15, 30, 60])
            .disabled(disabled)
        }
        section("媒体卡片") { artwork }
        section("页面状态") {
          MediaChoiceGroup(
            "页面状态", selection: $pageState,
            options: [(.empty, "空列表"), (.loading, "加载中"), (.failed, "加载失败")]
          ).frame(maxWidth: 320).frame(maxWidth: .infinity)
          Group {
            switch pageState {
            case .empty:
              MediaFavoritesEmptyState()
            case .loading:
              MediaLoading("正在加载收藏")
            case .failed:
              MediaEmptyState("无法加载收藏", systemImage: "wifi.exclamationmark") {
                Button("重新加载") { pageState = .loading }
              }
            }
          }.frame(maxWidth: .infinity, minHeight: 190)
        }
        section("分页与进度") {
          MediaPager(offset: $offset, more: offset < 100, pageSize: 50)
          HStack {
            let progress = Double(offset + 50) / 150
            MediaMeter(progress, accent: accent, ring: true).frame(width: 22, height: 22)
            MediaMeter(progress, accent: accent)
            Text(progress.formatted(.percent.precision(.fractionLength(0)))).monospacedDigit()
          }
        }
        section("导航") {
          ForEach(["电影", "剧集", "番剧"], id: \.self) { title in
            Button {
              selection = title
            } label: {
              MediaNavigationLabel(
                title, icon: title == "电影" ? "film" : "tv",
                selected: selection == title, tint: accent)
            }.buttonStyle(MediaCardButtonStyle()).accessibilityAddTraits(
              selection == title ? .isSelected : [])
          }
        }
      }.padding(18).frame(maxWidth: 720)
        .frame(maxWidth: .infinity)
    }
    .scrollDisabled(playback.panel != nil)
    .playerMenus(
      playback.panel, dismiss: { playback.panel = nil },
      menu: { GalleryPlayerMenu(playback: playback, panel: $0) }
    )
    .background(MediaPalette.surface(scheme))
    .foregroundStyle(.primary).tint(accent)
    .environment(\.colorScheme, scheme)
  }

  private func section(_ title: String, @ViewBuilder content: () -> some View)
    -> some View
  {
    VStack(alignment: .leading, spacing: 8) {
      MediaHeading(title)
      VStack(alignment: .leading, spacing: MediaMetrics.gap) { content() }
        .frame(maxWidth: .infinity, alignment: .leading).mediaCard()
    }
  }

  @ViewBuilder private var buttons: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 10) {
        primaryActions
        secondaryActions
      }.fixedSize()
      VStack(spacing: 10) {
        primaryActions
        secondaryActions
      }
    }.frame(maxWidth: .infinity).disabled(disabled)
    Divider()
    previewToggle("禁用按钮", isOn: $disabled)
  }

  private func previewToggle(_ title: String, isOn: Binding<Bool>) -> some View {
    MediaSettingRow(title) {
      Toggle(title, isOn: isOn).labelsHidden().toggleStyle(MediaSwitchStyle())
    }
  }

  private var primaryActions: some View {
    HStack {
      Button(saved ? "已保存" : "保存", systemImage: saved ? "checkmark" : "plus") {
        saved.toggle()
      }.buttonStyle(MediaButtonStyle(.primary))
      Button("重置") {
        playlistName = ""
        saved = false
        liked = false
      }.buttonStyle(MediaButtonStyle())
      Button(liked ? "取消收藏" : "收藏", systemImage: liked ? "heart.fill" : "heart") {
        liked.toggle()
      }.buttonStyle(MediaButtonStyle(.icon))
    }
  }

  private var secondaryActions: some View {
    HStack {
      Button(liked ? "已收藏" : "收藏", systemImage: liked ? "heart.fill" : "heart") {
        liked.toggle()
      }.buttonStyle(MediaButtonStyle(.capsule))
      Button("移除", role: .destructive) {
        playlistName = ""
        saved = false
        liked = false
      }
      .buttonStyle(MediaButtonStyle())
    }
  }

  @ViewBuilder private var artwork: some View {
    HStack(spacing: 14) {
      ArtworkFrame(aspect: 2 / 3, radius: 10) {
        GalleryLandscape().overlay(alignment: .bottom) {
          MediaBadge("4K", symbol: "film")
        }
      }.frame(width: 82)
      VStack(alignment: .leading, spacing: 6) {
        Text("暮色山海").font(.headline)
        Text("第 2 集 · 暮光").font(.subheadline).foregroundStyle(.secondary)
        MediaProgress(0.38)
        Text("已观看 38%").font(.caption).foregroundStyle(.secondary)
      }
    }.redacted(reason: loading ? .placeholder : []).modifier(LoadingPulse(enabled: loading))
    Divider()
    previewToggle("显示加载占位", isOn: $loading)
  }
}

private struct GalleryOptions: View {
  @State private var quality = "自动"
  @State private var fields: Set<String> = ["片名", "年份", "海报"]
  @State private var languages: Set<String> = ["普通话", "英语"]
  @State private var disabled = false
  private let choices = ["片名", "年份", "演职员", "海报", "简介", "评分"]

  var body: some View {
    Group {
      MediaSettingRow("播放画质") {
        MediaRadioGroup(
          "播放画质", selection: $quality,
          options: ["自动", "原画", "节省流量"].map { MediaOption($0, $0) })
      }
      Divider()
      VStack(alignment: .leading, spacing: 6) {
        HStack {
          Text("导出内容")
          Spacer()
          Text("已选 \(fields.count) / \(choices.count)")
            .font(.callout.monospacedDigit()).foregroundStyle(.secondary)
        }
        MediaCheckboxGroup(
          "导出内容", selection: $fields,
          options: choices.map { MediaOption($0, $0) }, selectAll: true)
        if fields.isEmpty {
          MediaNotice("请至少选择一项导出内容", .warning)
        }
      }
      Divider()
      MediaMultiChoice(
        "音轨语言", selection: $languages,
        options: ["普通话", "粤语", "英语", "日语", "韩语", "法语"].map {
          MediaOption($0, $0, disabled: $0 == "法语")
        })
    }.disabled(disabled)
    Divider()
    Toggle("禁用选择", isOn: $disabled).toggleStyle(MediaSwitchStyle())
  }
}

private enum GalleryState { case empty, loading, failed }

struct GalleryLandscape: View {
  var body: some View {
    Canvas { context, size in
      let width = size.width
      let height = size.height
      let sky = Gradient(colors: [
        Color(red: 0.11, green: 0.16, blue: 0.36), Color(red: 0.65, green: 0.39, blue: 0.52),
        Color(red: 1, green: 0.7, blue: 0.42),
      ])
      context.fill(
        Path(CGRect(origin: .zero, size: size)),
        with: .linearGradient(sky, startPoint: .zero, endPoint: CGPoint(x: 0, y: height * 0.65)))
      let radius = min(width, height) * 0.14
      context.fill(
        Path(
          ellipseIn: CGRect(
            x: width * 0.69 - radius, y: height * 0.36 - radius,
            width: radius * 2, height: radius * 2)),
        with: .color(Color(red: 1, green: 0.85, blue: 0.63)))
      for layer in 0..<4 {
        let depth = CGFloat(layer)
        var path = Path()
        path.move(to: CGPoint(x: 0, y: height))
        for point in 0...100 {
          let offset = CGFloat(point) / 100
          let ridge = sin(offset * 8 + depth * 3) * 0.08 + cos(offset * 18 + depth) * 0.036
          let level = 0.46 + depth * 0.105 + ridge + sin(offset * 70) * 0.009
          path.addLine(to: CGPoint(x: width * offset, y: height * level))
        }
        path.addLine(to: CGPoint(x: width, y: height))
        path.closeSubpath()
        context.fill(
          path,
          with: .color(
            Color(red: 0.05, green: 0.09, blue: 0.2)
              .opacity(0.36 + Double(layer) * 0.19)))
      }
    }.accessibilityHidden(true)
  }
}
