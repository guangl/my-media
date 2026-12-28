#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  /// AppKit shares text input and mouse tracking across windows. MainActor can
  /// run another test while an editor, marked text or a mouse press is active.
  /// Apply to a test or suite, acquiring once per case even for nested suites.
  struct ExclusiveAppKitInput: SuiteTrait, TestTrait, TestScoping {
    private static let queue = InputQueue()
    var isRecursive: Bool { true }

    func scopeProvider(for test: Test, testCase: Test.Case?) -> Self? {
      testCase == nil ? nil : self
    }

    func provideScope(
      for test: Test, testCase: Test.Case?, performing function: @Sendable () async throws -> Void
    ) async throws {
      try await Self.queue.run(function)
    }

    private actor InputQueue {
      private var occupied = false
      private var waiting: [CheckedContinuation<Void, Never>] = []

      func run(_ body: @Sendable () async throws -> Void) async throws {
        if occupied {
          await withCheckedContinuation { waiting.append($0) }
        }
        occupied = true
        defer {
          if waiting.isEmpty {
            occupied = false
          } else {
            waiting.removeFirst().resume()
          }
        }
        try Task.checkCancellation()
        try await body()
      }
    }
  }

  /// Exercise the controls in their own window without sending global key or
  /// pointer events. Locate list content by AppKit row bounds, not screen pixels.
  @MainActor final class SubscriptionWindow {
    let window: NSWindow

    init(_ root: some View, width: CGFloat = 820) {
      let host = NSHostingView(rootView: root.transaction { $0.disablesAnimations = true })
      host.sizingOptions = []
      window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: width, height: 760), styleMask: .borderless,
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.alphaValue = 0
      window.contentView = host
      window.orderBack(nil)
      host.layoutSubtreeIfNeeded()
    }

    func close() {
      window.orderOut(nil)
      window.contentView = nil
    }

    func controls<T: NSView>(_ type: T.Type) -> [T] {
      func descendants(_ view: NSView) -> [T] {
        if let control = view as? T { return [control] }
        return view.subviews.flatMap(descendants)
      }
      return window.contentView.map(descendants) ?? []
    }

    var rows: Int { controls(NSTableView.self).first?.numberOfRows ?? 0 }
    var fields: [NSTextField] { controls(NSTextField.self).filter(\.isEditable) }

    func wait(
      _ reason: String, sourceLocation: SourceLocation = #_sourceLocation, until ready: () -> Bool
    ) async throws {
      // Count layout passes so other tests using the main actor cannot exhaust
      // the five-second polling budget before the first view update.
      for _ in 0..<250 {
        try await Task.sleep(for: .milliseconds(20))
        window.contentView?.layoutSubtreeIfNeeded()
        if ready() {
          try await Task.sleep(for: .milliseconds(110))
          if ready() { return }
        }
      }
      try #require(ready(), "Timed out waiting for \(reason)", sourceLocation: sourceLocation)
    }

    func fill(_ text: String, field: Int = 0) throws {
      let fields = self.fields
      try #require(fields.indices.contains(field))
      let input = fields[field]
      input.stringValue = text
      input.delegate?.controlTextDidChange?(
        Notification(name: NSControl.textDidChangeNotification, object: input))
    }

    func search() async throws {
      // Flush the change notification before pressing Search so the query and
      // the button's enabled state describe the same keystroke.
      try await wait("editable query") { !self.fields.isEmpty }
      let input = try #require(fields.first)
      let frame = input.convert(input.bounds, to: nil)
      // The search field includes a clear button. Submit at the trailing end of its row.
      let table = try #require(controls(NSTableView.self).first)
      if !input.isDescendant(of: table) {
        try click(NSPoint(x: window.contentLayoutRect.maxX - 42, y: frame.midY))
        return
      }
      let row = table.row(at: table.convert(NSPoint(x: frame.midX, y: frame.midY), from: nil))
      try #require((0..<table.numberOfRows).contains(row))
      let bounds = table.rect(ofRow: row)
      let target = table.convert(NSPoint(x: bounds.maxX - 46, y: bounds.midY), to: nil)
      try click(NSPoint(x: target.x, y: frame.midY))
    }

    func selectLastSearchMode() throws {
      let input = try #require(fields.first)
      let frame = input.convert(input.bounds, to: nil)
      try click(NSPoint(x: window.contentLayoutRect.maxX - 64, y: frame.midY + 54))
    }

    func press(_ button: NSButton) throws {
      let rect = button.convert(button.bounds, to: nil)
      try click(NSPoint(x: rect.midX, y: rect.midY))
    }

    func press(
      row index: Int, fromStart leading: CGFloat? = nil, fromEnd trailing: CGFloat = 40,
      fromBottom bottom: CGFloat? = nil
    )
      throws
    {
      let table = try #require(controls(NSTableView.self).first)
      try #require((0..<table.numberOfRows).contains(index))
      let row = table.rect(ofRow: index)
      let point = NSPoint(
        x: leading.map { row.minX + $0 } ?? row.maxX - trailing,
        y: bottom.map { row.maxY - $0 } ?? row.midY)
      try click(table.convert(point, to: nil))
    }

    private static var clickNumber = 0

    func click(_ point: CGPoint) throws {
      Self.clickNumber += 1
      for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        let event = try #require(
          NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: Self.clickNumber, clickCount: 1, pressure: 1))
        window.sendEvent(event)
      }
    }
  }
#endif
