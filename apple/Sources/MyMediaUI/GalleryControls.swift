import Foundation
import SwiftUI

struct GalleryCaptions: View {
  @State private var opacity = 0.55
  @State private var size = 22
  @State private var locked = false
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    Text("远山渐暗，夜幕降临。")
      .font(.system(size: CGFloat(size), weight: .medium))
      .multilineTextAlignment(.center)
      .foregroundStyle(.white).shadow(color: .black.opacity(0.45), radius: 2, y: 1)
      .padding(.vertical, 3).padding(.horizontal, 10)
      .background(.black.opacity(opacity), in: .rect(cornerRadius: 6))
      .padding(16)
      .frame(maxWidth: .infinity, minHeight: 146, alignment: .bottom)
      .background { GalleryLandscape() }.clipShape(.rect(cornerRadius: 12))
    Group {
      MediaSlider("背景不透明度", value: $opacity, unit: "%", displayScale: 100)
      MediaAmount("字幕字号", $size, 12...36, "pt", [12, 16, 20, 22, 24, 28, 32, 36])
    }.disabled(locked)
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
    layout {
      Toggle("禁用调节", isOn: $locked).toggleStyle(MediaSwitchStyle())
        .fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: true)
      if !typeSize.isAccessibilitySize { Spacer() }
      Button {
        size = 22
        opacity = 0.55
      } label: {
        Label("还原字幕", systemImage: "arrow.counterclockwise")
      }.buttonStyle(MediaButtonStyle(.inline)).disabled(locked || (size == 22 && opacity == 0.55))
    }
  }
}

struct GallerySearch: View {
  private let titles = [
    (title: "月球来信", kind: "电影", year: "2025", symbol: "film"),
    (title: "暮色山海", kind: "剧集", year: "2024", symbol: "tv"),
    (title: "海岸线", kind: "纪录片", year: "2023", symbol: "safari"),
  ]
  @State private var query = ""
  @State private var kinds: Set<String> = []

  var body: some View {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    let matches = titles.filter {
      (term.isEmpty || $0.title.contains(term)) && (kinds.isEmpty || kinds.contains($0.kind))
    }
    MediaSearchField("搜索示例片名", text: $query)
    MediaFilterChips(
      "筛选作品类型", selections: $kinds, options: titles.map { MediaOption($0.kind, $0.kind) })
    if matches.isEmpty {
      MediaNotice("没有符合条件的作品") {
        Button("重置筛选") {
          query = ""
          kinds = []
        }
      }
    } else {
      Text("找到 \(matches.count) 部作品").font(.footnote).foregroundStyle(.secondary)
      ForEach(matches, id: \.title) { item in
        Divider()
        HStack {
          Image(systemName: item.symbol).foregroundStyle(.tint)
            .frame(minWidth: 22).accessibilityHidden(true)
          Text(item.title).fontWeight(.medium)
          Spacer()
          Text("\(item.kind) · \(item.year)").font(.callout).foregroundStyle(.secondary)
            .multilineTextAlignment(.trailing)
        }.accessibilityElement(children: .combine)
      }
    }
  }
}

struct GalleryNotices: View {
  @State private var kind = MediaNoticeKind.info

  var body: some View {
    MediaChoiceGroup(
      "反馈状态", selection: $kind,
      options: [(.info, "提示"), (.success, "成功"), (.warning, "警告"), (.error, "失败")]
    ).frame(maxWidth: 360)
    switch kind {
    case .info:
      MediaNotice("下载队列中还有 2 集等待开始。")
    case .success:
      MediaNotice("2 集已下载，可以离线观看。", .success)
    case .warning:
      MediaNotice("本机剩余空间不足，下载已暂停。", .warning)
    case .error:
      MediaNotice("下载失败，请检查服务器连接。", .error) {
        Button("重试") { kind = .success }
      }
    }
  }
}
