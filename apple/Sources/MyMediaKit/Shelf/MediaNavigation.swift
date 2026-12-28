import MyMediaUI
import SwiftUI

#if os(macOS)
  import AppKit
#endif

struct SavedFilters<Content: View>: View {
  @AppStorage private var data: Data?
  let content: ([String: CatalogRules]) -> Content

  init(
    address: String, library: String,
    @ViewBuilder content: @escaping ([String: CatalogRules]) -> Content
  ) {
    _data = AppStorage(LibraryLists.key(address, library))
    self.content = content
  }

  var body: some View {
    let lists = data.flatMap { try? JSONDecoder().decode(LibraryLists.self, from: $0) }
    content(lists?.saved ?? [:])
  }
}

#if os(macOS)
  // macOS keeps pushed destinations above the split view's detail root.
  @MainActor final class MediaStack {
    var destinations = Set<UUID>()
    var homeDetail: DismissAction?

    func requiresReset(from route: MediaRoute, to target: MediaRoute) -> Bool {
      !destinations.isEmpty || (route == target && target != .home)
    }
  }

  extension EnvironmentValues {
    @Entry var mediaStack: MediaStack?
  }

  private struct MediaDestination: ViewModifier {
    @Environment(\.mediaStack) private var stack
    @Environment(\.isPresented) private var presented
    @State private var id = UUID()

    func body(content: Content) -> some View {
      content.onAppear {
        if presented { stack?.destinations.insert(id) }
      }.onDisappear {
        stack?.destinations.remove(id)
      }
    }
  }

  private struct HomeDetailReturn: ViewModifier {
    @Environment(\.mediaStack) private var stack
    @Environment(\.dismiss) private var dismiss

    func body(content: Content) -> some View {
      content.onAppear { stack?.homeDetail = dismiss }
        .onDisappear { stack?.homeDetail = nil }
    }
  }
#endif

extension View {
  @ViewBuilder func homeDetailReturn() -> some View {
    #if os(macOS)
      modifier(HomeDetailReturn())
    #else
      self
    #endif
  }

  @ViewBuilder func mediaDestination() -> some View {
    #if os(macOS)
      modifier(MediaDestination())
    #else
      self
    #endif
  }

  @ViewBuilder func mediaPage() -> some View {
    #if os(macOS)
      modifier(MediaPageEntrance()).mediaDestination()
    #else
      self
    #endif
  }
}

#if os(macOS)
  struct BackSwipe: NSViewRepresentable {
    let back: () -> Void
    func makeNSView(context: Context) -> Sensor { Sensor() }
    func updateNSView(_ view: Sensor, context: Context) { view.back = back }
    static func dismantleNSView(_ view: Sensor, coordinator: ()) { view.stop() }

    final class Sensor: NSView {
      var back: (() -> Void)?
      private var monitor: Any?
      private var distance: CGFloat?
      override func hitTest(_ point: NSPoint) -> NSView? { nil }
      func stop() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        distance = nil
        back = nil
      }
      override func viewDidMoveToWindow() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        guard window != nil else {
          monitor = nil
          return
        }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
          guard let self, let window = self.window, window === event.window, window.isKeyWindow,
            !self.isHiddenOrHasHiddenAncestor, event.hasPreciseScrollingDeltas,
            self.visibleRect.contains(self.convert(event.locationInWindow, from: nil))
          else { return event }
          let delta = CGSize(
            width: event.scrollingDeltaX * (event.isDirectionInvertedFromDevice ? 1 : -1),
            height: event.scrollingDeltaY)
          return self.consume(
            phase: event.phase, point: event.locationInWindow, delta: delta, window: window)
            ? nil : event
        }
      }

      func consume(phase: NSEvent.Phase, point: CGPoint, delta: CGSize, window: NSWindow) -> Bool {
        if phase == .began {
          self.distance = nil
          var hit = window.contentView?.superview?.hitTest(point)
          while let view = hit {
            if let scroll = view as? NSScrollView,
              (scroll.documentView?.bounds.width ?? 0) > scroll.contentSize.width + 1
            {
              return false
            }
            hit = view.superview
          }
          self.distance = 0
        }
        guard let distance = self.distance, phase == .began || phase == .changed
        else { return false }
        let horizontalDelta =
          delta.width
        if abs(delta.height) > abs(horizontalDelta) || horizontalDelta < 0 {
          self.distance = nil
          return false
        }
        self.distance = distance + horizontalDelta
        if distance + horizontalDelta > 90 {
          self.distance = nil
          self.back?()
          return true
        }
        return false
      }
    }
  }

  private struct PageReturn: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.isPresented) private var presented

    var body: some View {
      if presented {
        BackSwipe { dismiss() }
      }
    }
  }

  private struct MediaPageEntrance: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.cinemaStyle) private var style
    @State private var entered = false

    func body(content: Content) -> some View {
      let moving = style.motion && !reduced && !entered
      content.opacity(moving ? 0.72 : 1)
        .background { if entered { PageReturn() } }
        .offset(y: moving ? 7 : 0)
        .onAppear {
          withAnimation(moving ? .smooth(duration: 0.21) : nil) { entered = true }
        }
        .onDisappear { entered = false }
    }
  }
#endif

#if os(macOS)
  struct MacNavigation {
    let select: (MediaRoute) -> Void
    let updates: () -> Void
  }

  struct MacTransport {
    let toggle: () -> Void
    let skip: (Int) -> Void
    let back: () -> Void
  }

  extension FocusedValues {
    @Entry var mediaNavigation: MacNavigation?
    @Entry var mediaTransport: MacTransport?
  }

  public struct MediaCommands: Commands {
    public init() {}
    @FocusedValue(\.mediaNavigation) private var navigation
    @FocusedValue(\.mediaTransport) private var transport
    public var body: some Commands {
      CommandGroup(after: .appInfo) {
        Button("检查更新…") { navigation?.updates() }.disabled(navigation == nil)
      }
      CommandMenu("导航") {
        Group {
          Button("搜索媒体库") { navigation?.select(.search) }.keyboardShortcut("k")
          Divider()
          Button("首页") { navigation?.select(.home) }.keyboardShortcut("1")
          Button("收藏") { navigation?.select(.favorites) }.keyboardShortcut("2")
          Button("下载") { navigation?.select(.downloads) }.keyboardShortcut("3")
        }.disabled(navigation == nil)
      }
      CommandMenu("播放") {
        Group {
          Button("播放或暂停") { transport?.toggle() }
          Button("快退") { transport?.skip(-1) }
          Button("快进") { transport?.skip(1) }
          Divider()
          Button("退出播放") { transport?.back() }.keyboardShortcut("[")
        }.disabled(transport == nil)
      }
    }
  }

  struct UpdatePanel: View {
    let server: String
    @Environment(\.dismiss) private var dismiss
    @State private var result: String?
    private var version: String {
      Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
    }
    var body: some View {
      VStack(spacing: 16) {
        Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 72, height: 72)
        MediaHeading("\(MediaIdentity.name) \(version)")
        if let result {
          Text(result).foregroundStyle(.secondary)
        } else {
          MediaLoading("正在读取服务器版本信息")
        }
        HStack(spacing: 20) {
          Link("查看发布页", destination: URL(string: "https://github.com/guangl/my-media/releases")!)
          Button("完成") { dismiss() }.buttonStyle(MediaButtonStyle(.primary)).keyboardShortcut(
            .defaultAction)
        }
      }.padding(28).frame(minWidth: 320)
        .task {
          do {
            guard !version.isEmpty else { throw URLError(.badServerResponse) }
            let release = try await StatusClient.release(server)
            result = release.message(installed: version)
          } catch { result = "无法获取版本信息，可在发布页手动查看。" }
        }
    }
  }
#endif
