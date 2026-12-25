import ActivityKit
import ImageIO
import SwiftUI
import WidgetKit

@main struct MediaWidgets: WidgetBundle {
  var body: some Widget {
    LibraryWidget()
    MyMediaLive()
    ResumeControl()
  }
}

private struct ResumeControl: ControlWidget {
  var body: some ControlWidgetConfiguration {
    StaticControlConfiguration(kind: "MyMedia.Continue") {
      ControlWidgetButton(action: ResumeMediaIntent()) {
        Label("继续观看", systemImage: "play.rectangle.fill")
      }
    }
    .displayName("继续观看")
    .description("在 MyMedia 中继续上次播放。")
  }
}

private struct LibraryEntry: TimelineEntry { let date = Date() }
private struct LibraryProvider: TimelineProvider {
  func placeholder(in context: Context) -> LibraryEntry { LibraryEntry() }
  func getSnapshot(in context: Context, completion: @escaping (LibraryEntry) -> Void) {
    completion(LibraryEntry())
  }
  func getTimeline(in context: Context, completion: @escaping (Timeline<LibraryEntry>) -> Void) {
    completion(Timeline(entries: [LibraryEntry()], policy: .never))
  }
}

private struct LibraryWidget: Widget {
  var body: some WidgetConfiguration {
    StaticConfiguration(kind: "MyMedia.Library", provider: LibraryProvider()) { _ in
      VStack(alignment: .leading, spacing: 12) {
        Label("MyMedia", systemImage: "play.rectangle.fill").font(.headline).foregroundStyle(.mint)
        Spacer(minLength: 0)
        Button(intent: ResumeMediaIntent()) {
          Label("继续观看", systemImage: "play.fill").font(.headline)
            .frame(maxWidth: .infinity, minHeight: 36)
        }.buttonStyle(.borderedProminent).tint(.mint).foregroundStyle(.black)
        HStack {
          Link(destination: URL(string: "mymedia://search")!) {
            Label("搜索", systemImage: "magnifyingglass")
          }
          Spacer()
          Link(destination: URL(string: "mymedia://downloads")!) {
            Label("下载", systemImage: "arrow.down.circle")
          }
        }.font(.subheadline.bold()).foregroundStyle(.white)
      }.containerBackground(for: .widget) {
        LinearGradient(
          colors: [Color(red: 0.08, green: 0.24, blue: 0.24), .black],
          startPoint: .topLeading, endPoint: .bottomTrailing)
      }
    }.configurationDisplayName("家庭媒体库")
      .description("继续观看、搜索影片或查看离线下载。")
      .supportedFamilies([.systemSmall, .systemMedium])
  }
}

private struct LivePanel<Control: View>: View {
  let state: MediaActivity.ContentState
  let downloading: Bool
  let stale: Bool
  let accent: Color
  let control: Control

  var body: some View {
    HStack(spacing: 12) {
      if let data = state.poster,
        let source = CGImageSourceCreateWithData(data as CFData, nil),
        let cover = CGImageSourceCreateImageAtIndex(source, 0, nil)
      {
        Image(decorative: cover, scale: 1)
          .resizable().scaledToFill().frame(width: 62, height: 93)
          .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
          .overlay {
            RoundedRectangle(cornerRadius: 9, style: .continuous)
              .strokeBorder(.white.opacity(0.16), lineWidth: 0.5)
          }
          .privacySensitive()
      }
      information
    }
    .foregroundStyle(.white).monospacedDigit().lineLimit(1).minimumScaleFactor(0.8)
  }

  private var information: some View {
    VStack(spacing: 12) {
      HStack(spacing: 8) {
        VStack(alignment: .leading, spacing: 5) {
          HStack(spacing: 6) {
            if state.poster == nil {
              Image(systemName: stale ? "clock" : (downloading ? "arrow.down.to.line" : "play.tv"))
            }
            Text(stale ? "等待更新" : state.phase)
            if !stale && !state.metric.isEmpty {
              Text("·")
              Text(state.metric)
            }
            Spacer(minLength: 0)
            if let percent = state.percent {
              Text(percent).font(.subheadline.bold())
            }
          }
          .font(.caption.weight(.semibold)).foregroundStyle(accent)
          Text(state.title).privacySensitive().font(.headline).truncationMode(.tail)
        }
        control
      }
      VStack(spacing: 7) {
        if let progress = state.progress {
          GeometryReader { track in
            Capsule().fill(.white.opacity(0.16))
              .overlay(alignment: .leading) {
                Capsule().fill(
                  LinearGradient(
                    colors: [accent.opacity(0.65), accent], startPoint: .leading,
                    endPoint: .trailing)
                ).frame(width: track.size.width * progress)
              }
          }.frame(height: 5).accessibilityHidden(true)
        }
        HStack {
          Text(state.detail)
          Spacer(minLength: 4)
          Text(state.summary).foregroundStyle(.white.opacity(0.74))
        }.font(.caption)
      }
    }
  }
}

struct MyMediaLive: Widget {
  private typealias Context = ActivityViewContext<MediaActivity>

  private func accent(_ value: Context) -> Color {
    if value.isStale { return .white.opacity(0.78) }
    if value.attributes.downloading { return Color(red: 0.48, green: 0.8, blue: 1) }
    return value.state.paused ? Color(red: 1, green: 0.77, blue: 0.44) : .mint
  }

  private func symbol(_ value: Context) -> String {
    if value.isStale { return "clock" }
    if value.attributes.downloading { return "arrow.down" }
    return value.state.paused ? "pause.fill" : "play.fill"
  }

  private func action(_ value: Context) -> some View {
    Group {
      if value.attributes.downloading {
        Link(destination: URL(string: "mymedia://downloads")!) {
          Image(systemName: "tray.full.fill").frame(width: 44, height: 44)
            .accessibilityLabel("打开下载")
        }
      } else {
        Button(intent: ToggleMediaIntent()) {
          Image(systemName: value.state.paused ? "play.fill" : "pause.fill")
            .frame(width: 44, height: 44)
            .accessibilityLabel(value.state.paused ? "播放" : "暂停")
        }.buttonStyle(.plain)
      }
    }
    .font(.headline).foregroundStyle(.black).background(accent(value), in: Circle())
  }

  private func panel(_ value: Context) -> some View {
    LivePanel(
      state: value.state, downloading: value.attributes.downloading, stale: value.isStale,
      accent: accent(value), control: action(value))
  }

  private func badge(_ value: Context) -> some View {
    ZStack {
      if let progress = value.state.progress {
        Circle().stroke(accent(value).opacity(0.25), lineWidth: 2)
        Circle().trim(from: 0, to: progress)
          .stroke(accent(value), style: StrokeStyle(lineWidth: 2, lineCap: .round))
          .rotationEffect(.degrees(-90))
      }
      Image(systemName: symbol(value)).font(.caption2.bold())
    }
    .aspectRatio(1, contentMode: .fit).padding(3).foregroundStyle(accent(value))
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(value.isStale ? "等待更新" : value.state.phase)
    .accessibilityValue(value.state.percent ?? "")
  }

  var body: some WidgetConfiguration {
    ActivityConfiguration(for: MediaActivity.self) { value in
      panel(value).padding(16)
        .background(
          LinearGradient(
            colors: [accent(value).opacity(0.14), .clear],
            startPoint: .topLeading, endPoint: .bottomTrailing)
        )
        .activityBackgroundTint(Color(red: 0.045, green: 0.07, blue: 0.11))
        .widgetURL(value.attributes.downloading ? URL(string: "mymedia://downloads") : nil)
    } dynamicIsland: { value in
      DynamicIsland {
        DynamicIslandExpandedRegion(.bottom) {
          panel(value).padding(.horizontal, 8).padding(.bottom, 4)
        }
      } compactLeading: {
        badge(value)
      } compactTrailing: {
        Text(value.isStale ? "…" : (value.state.percent ?? "—"))
          .font(.caption.bold().monospacedDigit()).lineLimit(1).minimumScaleFactor(0.7)
          .foregroundStyle(accent(value))
      } minimal: {
        badge(value)
      }
      .widgetURL(value.attributes.downloading ? URL(string: "mymedia://downloads") : nil)
      .keylineTint(accent(value))
    }
  }
}
