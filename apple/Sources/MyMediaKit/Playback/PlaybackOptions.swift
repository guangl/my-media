import MediaPlayerCore
import SwiftUI

#if os(macOS)
  import AVFoundation
#endif

extension PlayerScreen {
  var options: some View {
    VStack(spacing: 0) {
      HStack {
        Text(player.hasDiscOptions ? "原盘与输出" : "音频输出").font(.title2.bold())
        Spacer()
        Button("完成") { settings = false }.buttonStyle(.plain)
          .foregroundStyle(.tint).keyboardShortcut(.cancelAction)
      }.padding(20)
      Divider()
      Form {
        if let info = player.info {
          if player.hasDiscOptions { mediaOptions(info) }
          #if os(macOS)
            Section("音频输出") { CurrentOutput(player: player) }
          #endif
        }
      }.formStyle(.grouped).scrollContentBackground(.hidden)
    }.mediaPanelTheme()
      #if os(macOS)
        .mediaPanelSize(440, 440)
      #endif
  }

  @ViewBuilder private func mediaOptions(_ info: SessionInfo) -> some View {
    Section {
      if !info.discTitles.isEmpty && player.offline == nil {
        Picker("原盘标题", selection: Binding(get: { info.discTitle }, set: player.switchTitle)) {
          Text("主片").tag("")
          ForEach(info.discTitles, id: \.self) { title in Text(verbatim: title).tag(title) }
        }.disabled(player.switchingAudio)
      }
      if info.discAngles > 1 && player.offline == nil {
        Picker("原盘角度", selection: Binding(get: { player.discAngle }, set: player.switchAngle)) {
          Text("自动").tag(UInt32(0))
          ForEach(1...Int(min(info.discAngles, 255)), id: \.self) { number in
            Text("角度 \(number)").tag(UInt32(number))
          }
        }.disabled(player.switchingAudio)
      }
      if player.switchingAudio { ProgressView("正在切换播放轨道") }
      if !player.trackError.isEmpty { Text(player.trackError).foregroundStyle(.red) }
    }
  }
}

extension PlayerModel {
  var hasDiscOptions: Bool {
    guard let info, offline == nil else { return false }
    return !info.discTitles.isEmpty || info.discAngles > 1
  }

  func jump(to input: String) -> Bool {
    let parts = input.trimmingCharacters(in: .whitespaces).split(
      separator: ":", omittingEmptySubsequences: false)
    guard !parts.isEmpty, parts.count <= 3 else { return false }
    var seconds = 0.0
    for (index, text) in parts.enumerated() {
      guard let value = Double(text), value.isFinite, value >= 0, index == 0 || value < 60,
        index == parts.count - 1 || value.rounded() == value
      else { return false }
      seconds = seconds * 60 + value
    }
    guard seconds.isFinite, info != nil else { return false }
    seek(seconds)
    return true
  }

  func resetBuffer(limit: Int, cache: String) {
    endPreload()
    self.limit = limit
    self.cache = cache
    reload()
  }

}

// Match a temporary selection by description or language when the next file reorders its tracks.
struct SessionTrack {
  private let value: String
  private let label: String?

  init(_ kind: String, value: String, info: SessionInfo, offline: Bool) {
    self.value = value
    label = Self.tracks(kind, info, offline).first { $0.0 == value }?.1
  }

  private static func tracks(_ kind: String, _ info: SessionInfo, _ offline: Bool) -> [(
    String, String
  )] {
    let type = kind == "sid" ? "subtitle" : "audio"
    let rows = info.tracks.filter { $0.hasPrefix(type) } + (kind == "aid" ? info.externalAudio : [])
    var result = rows.enumerated().map { (String($0.offset + 1), $0.element) }
    if kind == "sid", !offline {
      result += info.sidecars.indices.map { (info.sidecarKey($0), info.sidecars[$0]) }
    }
    return result
  }

  func resolve(_ kind: String, info: SessionInfo, offline: Bool, native: Bool) -> String? {
    if value == "no" || value == "auto" { return value }
    guard let label else { return nil }
    let tracks = Self.tracks(kind, info, offline).filter { key, row in
      kind != "sid" || !native || Int(key) == nil || SubtitleWindow.supports(row)
    }
    if let match = tracks.first(where: { $0.1 == label }) { return match.0 }
    guard let language = TrackPreferences.language(label) else { return nil }
    return tracks.first { TrackPreferences.language($0.1) == language }?.0
  }
}

struct PlaybackPoint {
  var itemID = ""
  var title = ""
  var start = 0.0
  var end = 0.0
}

extension PlayerModel {
  func seekToPoint(_ mark: PlaybackPoint) { seek(mark.start) }
}
