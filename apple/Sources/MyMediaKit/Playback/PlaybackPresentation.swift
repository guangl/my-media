import SwiftUI

#if os(macOS)
  import AppKit

  @MainActor @Observable final class PlaybackPresentation {
    static let shared = PlaybackPresentation()
    struct Request: Identifiable {
      let id = UUID()
      let content: AnyView
      let finished: () -> Void
    }

    private(set) var request: Request?
    weak var window: NSWindow?
    private weak var origin: NSWindow?
    private var pendingFullscreen = false

    func attach(_ player: NSWindow, startFullscreen: Bool) {
      guard player !== window, request != nil else { return }
      window = player
      player.acceptsMouseMovedEvents = true
      pendingFullscreen = startFullscreen && !player.styleMask.contains(.fullScreen)
      enableFullscreen(player)
    }

    private func enableFullscreen(_ player: NSWindow) {
      var behavior = player.collectionBehavior
      behavior.subtract([.fullScreenNone, .fullScreenAuxiliary])
      behavior.insert(.fullScreenPrimary)
      if behavior != player.collectionBehavior { player.collectionBehavior = behavior }
    }

    func enterFullscreenIfReady(_ player: NSWindow) {
      guard pendingFullscreen, player === window, player.isVisible, player.isKeyWindow else {
        return
      }
      pendingFullscreen = false
      if !player.styleMask.contains(.fullScreen) { toggleFullscreen() }
    }

    func toggleFullscreen() {
      guard let window else { return }
      pendingFullscreen = false
      enableFullscreen(window)
      window.toggleFullScreen(nil)
    }

    func present(_ content: some View, from source: NSWindow?, finished: @escaping () -> Void = {})
    {
      let previous = request
      if let source, source !== window { origin = source }
      request = Request(content: AnyView(content), finished: finished)
      previous?.finished()
    }

    func closed(_ closedWindow: NSWindow) {
      guard closedWindow === window else { return }
      let previous = request
      let source = origin
      pendingFullscreen = false
      request = nil
      window = nil
      origin = nil
      previous?.finished()
      if source?.isVisible == true { source?.makeKeyAndOrderFront(nil) }
    }
  }

  private struct PlaybackWindowAnchor: NSViewRepresentable {
    let attach: (NSWindow) -> Void

    final class Anchor: NSView {
      var attach: ((NSWindow) -> Void)?

      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        Task { @MainActor [weak self] in
          guard let self, let window else { return }
          attach?(window)
        }
      }
    }

    func makeNSView(context: Context) -> Anchor { Anchor() }
    func updateNSView(_ view: Anchor, context: Context) { view.attach = attach }
    static func dismantleNSView(_ view: Anchor, coordinator: ()) { view.attach = nil }
  }

  extension EnvironmentValues {
    @Entry var playbackPresentation: PlaybackPresentation?
  }

  extension OpenWindowAction {
    @MainActor func play(_ content: some View, finished: @escaping () -> Void = {}) {
      PlaybackPresentation.shared.present(content, from: NSApp.keyWindow, finished: finished)
      self(id: "playback")
    }
  }

  public struct PlaybackScene: Scene {
    public init() {}
    public var body: some Scene {
      Window("播放器", id: "playback") {
        PlaybackWindowContent(presentation: .shared)
      }
      .defaultSize(width: 1080, height: 640)
      .windowResizability(.contentMinSize)
      .windowManagerRole(.principal)
      .defaultLaunchBehavior(.suppressed)
      .restorationBehavior(.disabled)
    }
  }

  struct PlaybackWindowContent: View {
    let presentation: PlaybackPresentation
    private let closeEvents = NotificationCenter.default.publisher(
      for: NSWindow.willCloseNotification)
    @AppStorage("startFullscreen") private var startFullscreen = true

    var body: some View {
      ZStack {
        Color.black
        if let request = presentation.request, presentation.window != nil {
          request.content.id(request.id).environment(\.playbackPresentation, presentation)
        }
      }
      .frame(minWidth: 560, minHeight: 360)
      .background {
        if presentation.request != nil {
          PlaybackWindowAnchor { window in
            presentation.attach(window, startFullscreen: startFullscreen)
          }.allowsHitTesting(false)
        }
      }
      // The view can attach before AppKit orders the window on screen.
      .task(id: presentation.window) {
        if let window = presentation.window { presentation.enterFullscreenIfReady(window) }
      }
      .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) {
        if let window = $0.object as? NSWindow { presentation.enterFullscreenIfReady(window) }
      }
      .onReceive(closeEvents) { event in
        if let window = event.object as? NSWindow { presentation.closed(window) }
      }
    }
  }
#endif

struct PlaybackLink<Destination: View, Label: View>: View {
  @ViewBuilder let destination: () -> Destination
  @ViewBuilder let label: () -> Label
  #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    @Environment(\.cinemaStyle) private var style
  #else
    @State private var presented = false
  #endif

  var body: some View {
    #if os(macOS)
      Button {
        openWindow.play(destination().environment(\.cinemaStyle, style))
      } label: {
        label()
      }
    #else
      Button {
        presented = true
      } label: {
        label()
      }
      .fullScreenCover(isPresented: $presented, content: destination)
    #endif
  }
}
