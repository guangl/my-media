import SwiftUI

extension PlayerScreen {
  // Controls disappear after five seconds. Keep their keyboard actions mounted.
  var playbackCommands: some View {
    HStack {
      #if os(macOS)
        PlaybackArrowKeys(model: player, seconds: skip) {
          visible = false
        }.id(revision)
      #endif
      Button("播放或暂停") {
        visible = true
        interaction = Date()
        player.pause(!player.paused)
      }
      .keyboardShortcut(KeyEquivalent(pauseKey.first ?? " "), modifiers: [])
      Button("快退") {
        visible = false
        player.seek(player.current - Double(rewind ?? skip))
      }
      .keyboardShortcut(KeyEquivalent(backKey.first ?? "j"), modifiers: [])
      Button("快进") {
        visible = false
        player.seek(player.current + Double(skip))
      }
      .keyboardShortcut(KeyEquivalent(forwardKey.first ?? "l"), modifiers: [])
      Button("上一集") { if let row = neighbor(-1) { select(row) } }
        .keyboardShortcut(KeyEquivalent(previousKey.first ?? "p"), modifiers: [])
      Button("下一集") { if let row = neighbor(1) { select(row) } }
        .keyboardShortcut(KeyEquivalent(nextKey.first ?? "n"), modifiers: [])
    }.frame(width: 0, height: 0).opacity(0).allowsHitTesting(false).accessibilityHidden(true)
  }

  #if os(macOS)
    var shortcutEditor: some View { ShortcutSettings() }
  #endif
}

#if os(macOS)
  struct ShortcutSettings: View {
    @AppStorage("pauseKey") private var pauseKey = " "
    @AppStorage("previousKey") private var previousKey = "p"
    @AppStorage("nextKey") private var nextKey = "n"
    @AppStorage("backKey") private var backKey = "j"
    @AppStorage("forwardKey") private var forwardKey = "l"

    var body: some View {
      Form { fields }.formStyle(.grouped).navigationTitle("自定义快捷键")
    }

    @ViewBuilder var fields: some View {
      Section("播放快捷键") {
        shortcut("播放或暂停", key: $pauseKey)
        shortcut("快退", key: $backKey)
        shortcut("快进", key: $forwardKey)
        shortcut("上一集", key: $previousKey)
        shortcut("下一集", key: $nextKey)
      }
      Section {
        Button {
          pauseKey = " "
          backKey = "j"
          forwardKey = "l"
          previousKey = "p"
          nextKey = "n"
        } label: {
          Text("恢复默认快捷键").foregroundStyle(.tint)
            .frame(maxWidth: .infinity, minHeight: 36).contentShape(Rectangle())
        }.buttonStyle(.plain)
      }
    }

    private func shortcut(_ title: String, key: Binding<String>) -> some View {
      let used = [pauseKey, backKey, forwardKey, previousKey, nextKey]
      let keys = " abcdefghijklmnopqrstuvwxyz0123456789".map { String($0) }
      return Picker(title, selection: key) {
        ForEach(keys, id: \.self) { value in
          Text(value == " " ? "空格" : value.uppercased()).tag(value)
            .disabled(used.contains(value) && key.wrappedValue != value)
        }
      }
    }
  }
#endif
