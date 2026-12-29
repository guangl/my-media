import MyMediaUI
import SwiftUI

#if os(macOS)
  import AppKit
#endif

extension PlayerScreen {
  // Controls disappear after three seconds. Keep their keyboard actions mounted.
  var playbackCommands: some View {
    HStack {
      #if os(macOS)
        PlaybackArrowKeys(model: player, seconds: skip, command: handleKey) {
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
        player.skipBy(-(rewind ?? skip))
      }
      .keyboardShortcut(KeyEquivalent(backKey.first ?? "j"), modifiers: [])
      Button("快进") {
        visible = false
        player.skipBy(skip)
      }
      .keyboardShortcut(KeyEquivalent(forwardKey.first ?? "l"), modifiers: [])
      if let previous = step(-1) {
        Button(previous.label) { select(previous.row) }
          .keyboardShortcut(KeyEquivalent(previousKey.first ?? "p"), modifiers: [])
      }
      if let next = step(1) {
        Button(next.label) { select(next.row) }
          .keyboardShortcut(KeyEquivalent(nextKey.first ?? "n"), modifiers: [])
      }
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
        }.buttonStyle(MediaCardButtonStyle())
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

#if os(macOS)
  extension PlayerScreen {
    func handleKey(_ event: NSEvent) -> Bool {
      let key = event.charactersIgnoringModifiers?.lowercased() ?? ""
      let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
      if flags == .command { return commandKey(event.keyCode) }
      if key == "?" || (flags == .shift && key == "/") {
        showingKeys = true
        return true
      }
      guard flags.isEmpty else { return false }
      return plainKey(event.keyCode, key: key)
    }

    private func commandKey(_ code: UInt16) -> Bool {
      switch code {
      case 123: chapter(-1)
      case 124: chapter(1)
      case 13: closePlayback()
      default: return false
      }
      return true
    }

    private func escape() {
      if choosingEpisode {
        choosingEpisode = false
      } else if showingSpeed {
        showingSpeed = false
      } else if phonePanel != nil {
        phonePanel = nil
      } else if fullscreen {
        toggleFullscreen()
      } else {
        visible = false
      }
    }

    private func plainKey(_ code: UInt16, key: String) -> Bool {
      switch code {
      case 53: escape()
      case 48: toggleDesktopPanel(.episodes)
      case 125: volume = max(0, volume - 0.05)
      case 126: volume = min(1, volume + 0.05)
      default:
        if [pauseKey, previousKey, nextKey, backKey, forwardKey].contains(key) { return false }
        return characterKey(key)
      }
      return true
    }

    private func characterKey(_ key: String) -> Bool {
      switch key {
      case "f": toggleFullscreen()
      case "m": SessionControls.toggleMute(volume: &volume, previous: &previousVolume)
      case "[": stepRate(-1)
      case "]": stepRate(1)
      case "\\": stepRate(0)
      case "s": cycleTrack("sid")
      case "a": cycleTrack("aid")
      default:
        guard let digit = Int(key), (0...9).contains(digit), let info = player.info else {
          return false
        }
        player.jumpTo(info.duration * Double(digit) / 10)
      }
      return true
    }

    var keyGuide: some View {
      VStack(alignment: .leading, spacing: 12) {
        MediaHeading("播放快捷键")
        Grid(alignment: .leading, horizontalSpacing: 28, verticalSpacing: 9) {
          ForEach(
            [
              [pauseKey == " " ? "空格" : pauseKey.uppercased(), "播放或暂停"],
              ["←  →", "快退或快进，长按持续移动"],
              [backKey.uppercased() + "  " + forwardKey.uppercased(), "快退或快进"],
              ["↑  ↓  M", "音量、静音"],
              ["F  Esc", "全屏、关闭面板或退出全屏"],
              [previousKey.uppercased() + "  " + nextKey.uppercased(), "上一集、下一集"],
              ["[  ]  \\", "减速、加速、恢复原速"],
              ["S  A", "开关字幕、切换音轨"],
              ["0 – 9", "跳转至 0% – 90%"],
              ["⌘ ←  ⌘ →", "上一章节、下一章节"],
              ["Tab  ⌘ W  ?", "选集、关闭播放器、快捷键"],
            ], id: \.last
          ) { row in
            GridRow {
              Text(row[0]).bold().monospaced()
              Text(row[1])
            }
          }
        }
        Button("完成") { showingKeys = false }.buttonStyle(MediaButtonStyle(.primary))
          .keyboardShortcut(.cancelAction)
      }.padding(26)
    }
  }
#endif
