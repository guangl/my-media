import MyMediaUI
import SwiftUI

struct NovelChapter: View {
  let context: LocalMediaContext
  let index: Int
  let fraction: Double
  let size: CGFloat
  let spacing: Int
  @State private var parts: [String] = []
  @State private var start = NovelLocation(part: 0)
  @State private var failed = false
  @State private var attempt = 0

  var body: some View {
    VStack(spacing: 0) {
      if parts.indices.contains(start.part) {
        NovelPage(
          text: parts[start.part], size: size, spacing: spacing,
          start: start, count: parts.count
        ) { ratio in
          context.report(LocalMediaPosition(index: index, fraction: ratio))
        }
        .id(start.part)
        if parts.count > 1 {
          HStack {
            Button("上一段") { start = NovelLocation(part: start.part - 1) }
              .disabled(start.part == 0)
            Spacer()
            Text("本章 \(start.part + 1) / \(parts.count) 段")
              .font(.caption).monospacedDigit().foregroundStyle(.secondary)
            Spacer()
            Button("下一段") { start = NovelLocation(part: start.part + 1) }
              .disabled(start.part + 1 == parts.count)
          }
          .buttonStyle(MediaButtonStyle(.inline))
          .padding(.horizontal)
          Divider()
        }
      } else if failed {
        MediaEmptyState(
          "章节读取失败", systemImage: "book.closed",
          description: Text("请检查网络或重新扫描书籍。")
        ) {
          Button("重试") { attempt += 1 }
        }
      } else {
        MediaLoading("正在读取章节…")
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .task(id: attempt) {
      guard parts.isEmpty else { return }
      failed = false
      do {
        let loaded = try await NovelText.split(context.chapter(index))
        guard !Task.isCancelled else { return }
        guard !loaded.isEmpty else {
          failed = true
          return
        }
        start = NovelLocation(fraction: fraction, count: loaded.count)
        parts = loaded
      } catch {
        if !Task.isCancelled { failed = true }
      }
    }
  }
}

private struct NovelPage: View {
  let text: String
  let size: CGFloat
  let spacing: Int
  let start: NovelLocation
  let count: Int
  let report: (Double) -> Void
  @Environment(\.scenePhase) private var phase
  @State private var offset: Double?
  @State private var reading = false
  @State private var previous: Double?
  @State private var lastSent = ContinuousClock.now

  private var progress: Double {
    NovelLocation(part: start.part, offset: offset ?? start.offset).fraction(count: count)
  }

  var body: some View {
    ScrollView {
      Text(verbatim: text)
        .font(.system(size: size, design: .serif))
        .lineSpacing(size * (spacing == 0 ? 0.3 : spacing == 2 ? 0.95 : 0.6))
        .textSelection(.enabled)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: size * 38, alignment: .leading)
        .padding(.horizontal, 20).padding(.vertical, 28)
        .frame(maxWidth: .infinity)
    }
    .defaultScrollAnchor(UnitPoint(x: 0, y: start.offset), for: .initialOffset)
    .defaultScrollAnchor(UnitPoint(x: 0, y: offset ?? start.offset), for: .sizeChanges)
    .onScrollGeometryChange(for: Double?.self) { geometry in
      Self.offset(in: geometry)
    } action: { _, value in
      guard reading, let value else { return }
      offset = value
      if lastSent.duration(to: .now) >= .seconds(1) { flush() }
    }
    .onScrollPhaseChange { _, state, context in
      if state == .idle {
        if reading, let value = Self.offset(in: context.geometry) { offset = value }
        reading = false
        flush()
      } else if state == .interacting || state == .decelerating || state == .animating {
        reading = true
      }
    }
    .onAppear { flush() }
    .onChange(of: phase) { if phase != .active { flush() } }
    .onDisappear { flush() }
    ProgressView(value: progress)
      .progressViewStyle(.linear)
      .accessibilityLabel("本章阅读进度")
  }

  private nonisolated static func offset(in geometry: ScrollGeometry) -> Double? {
    let insets = geometry.contentInsets
    let height =
      geometry.contentSize.height + insets.top + insets.bottom - geometry.containerSize.height
    guard height > 0 else { return nil }
    return min(1, max(0, (geometry.contentOffset.y + insets.top) / height))
  }

  private func flush() {
    let value = progress
    guard value != previous else { return }
    previous = value
    lastSent = .now
    report(value)
  }
}
