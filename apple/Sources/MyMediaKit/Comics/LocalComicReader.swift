import MyMediaUI
import SwiftUI

struct LocalComicReader: View {
  let context: LocalMediaContext
  @State private var pages: LocalComicPages
  @AppStorage private var rightToLeft: Bool
  @State private var fitWidth = false
  @State private var zoom: CGFloat = 1
  @GestureState private var pinch: CGFloat = 1
  @State private var jumping = false
  @State private var draft = ""

  init(context: LocalMediaContext) {
    self.context = context
    _pages = State(initialValue: LocalComicPages(total: context.total, start: context.start.index))
    _rightToLeft = AppStorage(wrappedValue: false, "comicRightToLeft." + context.item.id)
  }

  var body: some View {
    if pages.total == 0 {
      ContentUnavailableView("没有可阅读的页面", systemImage: "book.closed")
    } else {
      let token = pages.request
      VStack(spacing: 0) {
        canvas
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .background(.secondary.opacity(0.09))
          .task(id: token) {
            await pages.load(token) { index in
              try await context.page(index)
            } report: { index in
              context.report(LocalMediaPosition(index: index))
            }
          }
        Divider()
        controls
      }.alert("跳至页码", isPresented: $jumping) {
        TextField("页码", text: $draft)
          #if os(iOS)
            .keyboardType(.numberPad)
          #endif
        Button("取消", role: .cancel) {}
        Button("前往") {
          if let page = pages.target(draft) { pages.show(page) }
        }.disabled(pages.target(draft) == nil)
      } message: {
        Text("请输入 1 至 \(pages.total) 之间的页码")
      }
    }
  }

  @ViewBuilder private var canvas: some View {
    if let image = pages.image {
      GeometryReader { proxy in
        let width = proxy.size.width
        let height = proxy.size.height
        let aspect = CGFloat(image.width) / CGFloat(image.height)
        let pageWidth = (fitWidth ? width : min(width, height * aspect)) * boundedZoom(zoom * pinch)
        ScrollView([.horizontal, .vertical]) {
          Image(image, scale: 1, label: Text("第 \(pages.index + 1) 页")).resizable()
            .frame(width: pageWidth, height: pageWidth / aspect)
            .frame(minWidth: width, minHeight: height)
        }
        .scrollBounceBehavior(.basedOnSize)
        .defaultScrollAnchor(rightToLeft ? .topTrailing : .topLeading, for: .initialOffset)
        .defaultScrollAnchor(.center, for: .sizeChanges)
        .id(pages.index)
        .contentShape(Rectangle())
        .simultaneousGesture(
          DragGesture(minimumDistance: 18).onEnded { drag in
            guard pageWidth <= width, pinch == 1 else { return }
            pages.swipe(drag.translation, rightToLeft: rightToLeft)
          }
        )
        .simultaneousGesture(
          MagnifyGesture()
            .updating($pinch) { gesture, scale, _ in scale = gesture.magnification }
            .onEnded { gesture in zoom = boundedZoom(zoom * gesture.magnification) }
        )
        .onTapGesture(count: 2) { zoom = zoom == 1 ? 2 : 1 }
        .accessibilityAdjustableAction { direction in
          pages.show(pages.index + (direction == .increment ? 1 : -1))
        }
      }
    } else if pages.failed {
      VStack(spacing: 12) {
        Label("无法读取第 \(pages.index + 1) 页", systemImage: "photo.badge.exclamationmark")
        Button("重试本页", systemImage: "arrow.clockwise") { pages.retry() }
          .buttonStyle(MediaButtonStyle())
      }
    } else {
      ProgressView("正在读取第 \(pages.index + 1) 页…")
    }
  }

  private func boundedZoom(_ scale: CGFloat) -> CGFloat {
    min(3, max(0.5, scale))
  }

  private var controls: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 30) {
        navigation
        display
      }.fixedSize()
      VStack(spacing: 8) {
        display
        navigation
      }
    }
    .monospacedDigit()
    .buttonStyle(MediaButtonStyle(.icon))
    .lineLimit(1)
    .padding(10)
  }

  private var navigation: some View {
    let step = rightToLeft ? -1 : 1
    return HStack(spacing: 12) {
      Button(rightToLeft ? "下一页" : "上一页", systemImage: "chevron.left") {
        pages.show(pages.index - step)
      }
      .disabled(jumping || !(0..<pages.total).contains(pages.index - step))
      .keyboardShortcut(.leftArrow, modifiers: [])
      Button {
        draft = ""
        jumping = true
      } label: {
        Text(verbatim: "\(pages.index + 1) / \(pages.total)").minimumScaleFactor(0.7)
      }
      .buttonStyle(MediaButtonStyle(.capsule))
      .accessibilityLabel("第 \(pages.index + 1) 页，共 \(pages.total) 页")
      .accessibilityHint("输入页码跳转").help("跳至页码").keyboardShortcut("g")
      Button(rightToLeft ? "上一页" : "下一页", systemImage: "chevron.right") {
        pages.show(pages.index + step)
      }
      .disabled(jumping || !(0..<pages.total).contains(pages.index + step))
      .keyboardShortcut(.rightArrow, modifiers: [])
    }
  }

  private var display: some View {
    HStack(spacing: 8) {
      Button(
        rightToLeft ? "从右向左阅读" : "从左向右阅读",
        systemImage: rightToLeft ? "arrow.left.to.line" : "arrow.right.to.line"
      ) { rightToLeft.toggle() }
      .accessibilityHint("切换阅读方向").help("切换阅读方向")
      Button(
        fitWidth ? "适应整页" : "适应宽度",
        systemImage: fitWidth ? "arrow.up.left.and.arrow.down.right" : "arrow.left.and.right"
      ) {
        fitWidth.toggle()
        zoom = 1
      }.help(fitWidth ? "适应整页" : "适应宽度")
      Button("缩小", systemImage: "minus.magnifyingglass") { zoom = boundedZoom(zoom - 0.25) }
        .disabled(zoom <= 0.5).keyboardShortcut("-").help("缩小")
      Button {
        zoom = 1
      } label: {
        Text(zoom, format: .percent.precision(.fractionLength(0)))
          .frame(minWidth: MediaMetrics.height)
      }
      .buttonStyle(MediaButtonStyle(.inline)).accessibilityLabel("重置缩放")
      .help("重置缩放").keyboardShortcut("0")
      Button("放大", systemImage: "plus.magnifyingglass") { zoom = boundedZoom(zoom + 0.25) }
        .disabled(zoom >= 3).keyboardShortcut("=").help("放大")
    }
  }
}
