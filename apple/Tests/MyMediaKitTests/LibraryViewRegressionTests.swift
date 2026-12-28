#if os(macOS)
  import AppKit
  import Foundation
  import MyMediaAPI
  import SwiftUI
  import Testing

  @testable import MyMediaKit
  @testable import MyMediaUI

  // Host controls without presenting a window or sending events to the user's application.
  @MainActor final class LibraryRegressionWindow {
    private let window: NSWindow
    private let host: NSView

    init(_ content: some View) {
      host = NSHostingView(rootView: content.frame(width: 960, height: 800))
      host.frame = NSRect(x: 0, y: 0, width: 960, height: 800)
      window = NSWindow(
        contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
      window.contentView = host
      host.layoutSubtreeIfNeeded()
    }

    func unmount() { window.contentView = nil }

    func controls<T: NSView>(_ type: T.Type) -> [T] {
      func children(_ view: NSView) -> [T] {
        var result = [T]()
        if let value = view as? T { result.append(value) }
        return result + view.subviews.flatMap { children($0) }
      }
      return children(host)
    }

    func wait(until ready: () -> Bool, sourceLocation: SourceLocation = #_sourceLocation)
      async throws
    {
      // Count layout passes so other tests using the main actor cannot exhaust
      // the five-second polling budget before the first view update.
      for _ in 0..<250 {
        host.layoutSubtreeIfNeeded()
        if ready() { return }
        try await Task.sleep(for: .milliseconds(20))
      }
      try #require(
        ready(), "The control did not reach the expected state", sourceLocation: sourceLocation)
    }

    func field(_ name: String) -> NSTextField? {
      controls(NSTextField.self).first { $0.isEditable && $0.placeholderString == name }
    }

    func enter(_ text: String, in name: String) async throws -> NSTextView {
      try await wait { self.field(name) != nil }
      let field = try #require(field(name))
      try #require(window.makeFirstResponder(field))
      let editor = try #require(field.currentEditor() as? NSTextView)
      editor.insertText(
        text, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
      try await wait { editor.string == text }
      return editor
    }

    func confirm() throws {
      let event = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, characters: "\r",
          charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
      try #require(window.performKeyEquivalent(with: event))
    }
  }

  @MainActor
  @Suite(.serialized, ExclusiveAppKitInput())
  struct LibraryViewRegressionTests {
    private let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)

    @Test func recentSearchesCommitOnlyOnSubmitAndStayLocalToTheirServer() async throws {
      let history = RecentSearches(address: client.address)
      let other = RecentSearches(address: client.address + "-other")
      defer {
        history.clear()
        other.clear()
      }
      history.remember("远方来信")
      other.remember("旧日时光")
      var closed = false
      let panel = LibraryRegressionWindow(
        MediaHome(address: client.address, searching: true, closeSearch: { closed = true }))
      defer { panel.unmount() }
      let editor = try await panel.enter("从前慢", in: "搜索媒体库")
      #expect(history.values == ["远方来信"])
      editor.insertNewline(nil)
      try await panel.wait { history.values.first == "从前慢" }
      #expect(history.values == ["从前慢", "远方来信"])
      #expect(other.values == ["旧日时光"])
      #expect(!closed)
    }

    @Test func defaultActionCommitsEditedPlaylistAndRefreshesOnlyOnce() async throws {
      let suite = UUID().uuidString
      let storage = try #require(UserDefaults(suiteName: suite))
      defer { storage.removePersistentDomain(forName: suite) }
      var requests = [ShelfCall]()
      var server = ShelfData()
      let store = ShelfStore(client: client, storage: storage) { request in
        requests.append(request)
        if request.action == "save" { server.playlists = [request.playlist] }
        return server
      }
      var saved = [Playlist?]()
      var changed = false
      let draft = Playlist.new()
      let panel = LibraryRegressionWindow(
        PlaylistEditor(
          store: store, list: draft,
          changed: Binding(get: { changed }, set: { changed = $0 }),
          finish: { saved.append($0) }))
      defer { panel.unmount() }
      _ = try await panel.enter("周末片单", in: "输入播放列表名称")
      try await panel.wait { changed }
      #expect(requests.isEmpty && saved.isEmpty)
      try panel.confirm()
      try await panel.wait { requests.count >= 2 && !store.busy }
      var expected = draft
      expected.title = "周末片单"
      #expect(saved == [expected])
      #expect(requests.map(\.action) == ["save", "list"])
      #expect(requests.first?.playlist == expected)
      #expect(store.data.playlists == [expected])
      #expect(store.pending.isEmpty)
    }

    @Test func playlistBatchScopeCannotSaveAnIncompleteSeason() async throws {
      let suite = UUID().uuidString
      let storage = try #require(UserDefaults(suiteName: suite))
      defer { storage.removePersistentDomain(forName: suite) }
      var requests = [String]()
      let store = ShelfStore(client: client, storage: storage) { request in
        requests.append(request.action)
        return ShelfData()
      }
      let item = Clip.with {
        $0.id = UUID().uuidString
        $0.libraryID = UUID().uuidString
        $0.episode = "1"
        $0.series = "远行"
        $0.playable = true
      }
      var selection = PlaylistSelection(items: [item.id])
      selection.season = [item.id, UUID().uuidString]
      selection.series = selection.season + [UUID().uuidString]
      let destination = PlaylistDestination(store: store, selection: selection, source: item)
      let options = destination.scopeOptions
      try #require(options.map(\.1) == ["本集", "本季", "整部作品"])
      try #require(options.map(\.0) == [.current, .season, .series])
      let panel = SubscriptionWindow(destination)
      defer { panel.close() }
      func playlistField() -> NSTextField? {
        panel.fields.first { $0.placeholderString == "播放列表名称" }
      }
      try await panel.wait("initial playlist field") { playlistField() != nil && !requests.isEmpty }
      let input = try #require(playlistField())
      let content = try #require(input.enclosingScrollView?.documentView)
      // The choice group is the first row, inside the same insets as the playlist field.
      let row = content.bounds.insetBy(dx: Cinema.inset, dy: Cinema.inset)
      let centerY =
        content.isFlipped ? row.minY + MediaMetrics.height / 2 : row.maxY - MediaMetrics.height / 2
      for index in [1, 0, 2, 0] {
        let centerX = row.minX + row.width * (CGFloat(index) + 0.5) / CGFloat(options.count)
        try panel.click(content.convert(CGPoint(x: centerX, y: centerY), to: nil))
        try await panel.wait(options[index].1) { (playlistField() != nil) == (index == 0) }
      }
      #expect(requests == ["list"])
      #expect(store.pending.isEmpty && store.data.playlists.isEmpty)
    }
  }
#endif
