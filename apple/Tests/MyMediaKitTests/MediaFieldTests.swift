#if os(macOS)
  import AppKit
  import MyMediaUI
  import Observation
  import SwiftUI
  import Testing

  @MainActor @Observable private final class FieldModel {
    var name = ""
    var submissions = [String]()
  }

  @MainActor
  struct MediaFieldTests {
    @Test(ExclusiveAppKitInput())
    func nativeEditingCommitsOnlyOnReturn() async throws {
      @Bindable var model = FieldModel()
      let field = TextField("播放列表名称", text: $model.name)
        .mediaField()
        .onSubmit { model.submissions.append(model.name) }
      let host = SubscriptionWindow(field, width: 220)
      defer { host.close() }
      try await host.wait("playlist editor") { !host.fields.isEmpty }
      let input = try #require(host.fields.first)
      #expect(input.placeholderString == "播放列表名称")
      try #require(host.window.makeFirstResponder(input))
      let editor = try #require(input.currentEditor() as? NSTextView)
      let name = "  周末电影  "
      editor.insertText(name, replacementRange: NSRange(location: 0, length: 0))
      try await host.wait("edited name") { model.name == name }
      #expect(input.currentEditor() === editor)
      #expect(model.submissions.isEmpty)
      editor.insertNewline(nil)
      try await host.wait("submit playlist name") { model.submissions == [name] }
    }

    @Test func disabledFieldKeepsItsValueAndCannotBeEdited() async throws {
      let field = TextField("播放列表名称", text: .constant("周末电影")).mediaField().disabled(true)
      let host = SubscriptionWindow(field, width: 180)
      defer { host.close() }
      try await host.wait("disabled editor") { !host.controls(NSTextField.self).isEmpty }
      let input = try #require(host.controls(NSTextField.self).first)
      #expect(input.stringValue == "周末电影")
      #expect(!input.isEditable || !input.isEnabled)
    }
  }
#endif
