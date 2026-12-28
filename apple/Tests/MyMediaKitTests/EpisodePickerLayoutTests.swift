#if os(macOS)
  import AppKit
  import MyMediaAPI
  import SwiftUI
  import Testing

  @testable import MyMediaKit

  @MainActor private func scrollView(_ view: NSView) -> NSScrollView? {
    if let scroll = view as? NSScrollView { return scroll }
    for child in view.subviews {
      if let scroll = scrollView(child) { return scroll }
    }
    return nil
  }

  @Test @MainActor func lastEpisodeRemainsVisibleAfterCardWidthChanges() async throws {
    let rows = episodeRows(count: 24)
    func picker(_ season: [Clip], _ index: Int) -> some View {
      EpisodePicker(
        client: PlaybackClient(address: "file:///isolated"), episodes: season,
        current: season[index], resume: nil, window: EpisodeWindow(), request: { _ in },
        controls: { EmptyView() })
    }
    let host = NSHostingView(rootView: picker(rows, 23))
    host.sizingOptions = []
    let window = NSWindow(
      contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    func laidOutStrip() async throws -> NSScrollView {
      host.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(200))
      return try #require(scrollView(host))
    }
    for width in [760, 1180] {
      window.setContentSize(CGSize(width: width, height: 330))
      let scroll = try await laidOutStrip()
      let document = try #require(scroll.documentView)
      #expect(document.bounds.width > CGFloat(width))
      #expect(document.bounds.maxX - scroll.documentVisibleRect.maxX <= 5)
    }
    let strip = try #require(scrollView(host))
    let target = strip.documentVisibleRect.minX - strip.contentSize.width / 5
    strip.contentView.scroll(to: CGPoint(x: target, y: 0))
    try await Task.sleep(for: .milliseconds(200))
    #expect(strip.documentVisibleRect.minX >= target - 5)
    #expect(strip.documentVisibleRect.minX <= target + 5)
    let other = episodeRows(count: 24, season: "2")
    for _ in 0..<2 {
      host.rootView = picker(other, 0)
      let first = try await laidOutStrip()
      #expect(abs(first.documentVisibleRect.minX) <= 5)
      host.rootView = picker(rows, 23)
      let last = try await laidOutStrip()
      let document = try #require(last.documentView)
      #expect(document.bounds.maxX - last.documentVisibleRect.maxX <= 5)
    }
  }
#endif
