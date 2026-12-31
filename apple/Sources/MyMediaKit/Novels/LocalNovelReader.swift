import MyMediaAPI
import MyMediaUI
import SwiftUI

struct LocalNovelReader: View {
  let context: LocalMediaContext
  @State private var index: Int
  @State private var fraction: Double
  @State private var directory = false
  @State private var settings = false
  @AppStorage("novel.fontSize") private var size = 20
  @AppStorage("novel.spacing") private var spacing = 1
  @AppStorage("novel.theme") private var theme = NovelTheme.automatic
  @Environment(\.colorScheme) private var scheme

  init(context: LocalMediaContext) {
    self.context = context
    let start = context.start
    let valid = context.units.indices.contains(start.index)
    _index = State(initialValue: valid ? start.index : 0)
    _fraction = State(initialValue: valid ? start.fraction : 0)
  }

  var body: some View {
    VStack(spacing: 0) {
      if context.units.indices.contains(index) {
        controls(context.units[index])
        Divider()
        NovelChapter(
          context: context, index: index, fraction: fraction,
          size: CGFloat(min(32, max(14, size))), spacing: spacing
        ).id(index)
        navigation
      } else {
        MediaEmptyState("没有可读章节", systemImage: "book.closed")
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(theme.background(scheme).ignoresSafeArea())
    .sheet(isPresented: $directory) {
      NovelDirectory(units: context.units, current: index, select: choose)
    }
    .sheet(isPresented: $settings) { preferences }
    .environment(\.colorScheme, theme.scheme ?? scheme)
  }

  private func controls(_ unit: Mymedia_V1_ContentUnit) -> some View {
    HStack(spacing: 12) {
      Button("目录", systemImage: "list.bullet") { directory = true }
        .buttonStyle(MediaButtonStyle(.inline))
      Text(unit.group.isEmpty ? unit.title : unit.group + " · " + unit.title)
        .font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
        .frame(maxWidth: .infinity)
      Button("阅读设置", systemImage: "textformat.size") { settings = true }
        .buttonStyle(MediaButtonStyle(.icon))
    }.padding(.horizontal).padding(.vertical, 6)
  }

  private var navigation: some View {
    HStack {
      Button("上一章") { choose(index - 1) }.disabled(index == 0)
      Spacer()
      Text("\(index + 1) / \(context.units.count)")
        .monospacedDigit().foregroundStyle(.secondary)
        .accessibilityLabel("第 \(index + 1) 章，共 \(context.units.count) 章")
      Spacer()
      Button("下一章") { choose(index + 1) }.disabled(index + 1 >= context.units.count)
    }
    .buttonStyle(MediaButtonStyle(.inline))
    .padding(.horizontal).padding(.vertical, 4)
  }

  private func choose(_ next: Int) {
    guard next != index, context.units.indices.contains(next) else { return }
    fraction = 0
    index = next
  }

  private var preferences: some View {
    NavigationStack {
      Form {
        MediaAmount("字号", $size, 14...32, "磅", [16, 18, 20, 24, 28, 32])
        Section("行距") {
          MediaChoiceGroup("行距", selection: $spacing, options: [(0, "紧凑"), (1, "标准"), (2, "宽松")])
        }
        Section("阅读主题") {
          MediaChoiceGroup(
            "阅读主题", selection: $theme,
            options: [(.automatic, "跟随应用"), (.paper, "暖纸"), (.night, "夜间")])
        }
        Button("恢复默认设置") {
          size = 20
          spacing = 1
          theme = .automatic
        }.buttonStyle(MediaButtonStyle(.inline))
      }
      .formStyle(.grouped)
      .navigationTitle("阅读设置")
      .toolbar {
        ToolbarItem(placement: .confirmationAction) { Button("完成") { settings = false } }
      }
    }
    #if os(macOS)
      .frame(minWidth: 360, idealWidth: 430, minHeight: 390)
    #else
      .presentationDetents([.medium, .large])
    #endif
  }
}

private enum NovelTheme: String {
  case automatic, paper, night

  var scheme: ColorScheme? {
    switch self {
    case .automatic: nil
    case .paper: .light
    case .night: .dark
    }
  }

  func background(_ scheme: ColorScheme) -> Color {
    switch self {
    case .automatic: MediaPalette.surface(scheme)
    case .paper: Color(red: 0.965, green: 0.933, blue: 0.863)
    case .night: Color(red: 0.09, green: 0.102, blue: 0.125)
    }
  }
}
