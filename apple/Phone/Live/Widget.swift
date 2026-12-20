import ActivityKit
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

struct MyMediaLive: Widget {
  private typealias Context = ActivityViewContext<MediaActivity>
  private func symbol(_ value: Context) -> String {
    value.attributes.downloading
      ? "arrow.down.circle.fill" : (value.state.paused ? "pause.fill" : "play.fill")
  }

  private func action(_ value: Context) -> some View {
    Group {
      if value.attributes.downloading {
        Link(destination: URL(string: "mymedia://downloads")!) {
          Image(systemName: "tray.full.fill").accessibilityLabel("打开下载")
        }
      } else {
        Button(intent: ToggleMediaIntent()) {
          Image(systemName: value.state.paused ? "play.fill" : "pause.fill")
            .accessibilityLabel(value.state.paused ? "播放" : "暂停")
        }.buttonStyle(.plain)
      }
    }.frame(width: 44, height: 44).background(.white.opacity(0.12), in: Circle())
  }

  private func label(_ value: Context) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(value.state.title).font(.headline).privacySensitive().lineLimit(1)
      Text(value.isStale ? "等待更新" : value.state.detail).monospacedDigit().font(.caption)
        .foregroundStyle(.secondary)
    }.frame(maxWidth: .infinity, alignment: .leading)
  }

  var body: some WidgetConfiguration {
    ActivityConfiguration(for: MediaActivity.self) { value in
      VStack(spacing: 10) {
        HStack(spacing: 12) {
          Image(systemName: symbol(value)).font(.title2).foregroundStyle(.mint)
          label(value)
          Text(value.state.percent).font(.subheadline.monospacedDigit())
          action(value)
        }
        ProgressView(value: value.state.progress).tint(.mint)
      }.padding(16).foregroundStyle(.white)
        .activityBackgroundTint(Color(red: 0.06, green: 0.09, blue: 0.13))
        .widgetURL(value.attributes.downloading ? URL(string: "mymedia://downloads") : nil)
    } dynamicIsland: { value in
      DynamicIsland {
        DynamicIslandExpandedRegion(.leading) {
          Image(systemName: symbol(value)).font(.title2).foregroundStyle(.mint).padding(8)
        }
        DynamicIslandExpandedRegion(.center) { label(value) }
        DynamicIslandExpandedRegion(.trailing) { action(value) }
        DynamicIslandExpandedRegion(.bottom) {
          HStack {
            ProgressView(value: value.state.progress).tint(.mint)
            Text(value.state.percent).font(.caption.monospacedDigit())
          }.padding(.horizontal, 8)
        }
      } compactLeading: {
        Image(systemName: symbol(value)).foregroundStyle(.mint)
      } compactTrailing: {
        Text(value.state.percent).font(.caption.monospacedDigit()).foregroundStyle(.mint)
      } minimal: {
        ZStack {
          Circle().stroke(.mint.opacity(0.25), lineWidth: 2)
          Circle().trim(from: 0, to: value.state.progress).stroke(.mint, lineWidth: 2)
            .rotationEffect(.degrees(-90))
          Image(systemName: symbol(value)).font(.caption2)
        }.padding(3)
      }
      .widgetURL(value.attributes.downloading ? URL(string: "mymedia://downloads") : nil)
      .keylineTint(.mint)
    }
  }
}
