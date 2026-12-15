import Foundation
import SwiftUI

struct TrackPreferences {
  let scope: String?
  let defaults: UserDefaults

  init(_ clip: Clip, server: String, defaults: UserDefaults = .standard) {
    self.defaults = defaults
    let identifiers = [server, clip.libraryID, clip.series, clip.detail("year")]
    scope = clip.series.isEmpty ? nil : identifiers.map { "\($0.utf8.count):\($0)" }.joined()
  }

  static func language(_ row: String) -> String? {
    let tokens = row.lowercased().components(separatedBy: CharacterSet.alphanumerics.inverted)
    for (language, codes) in [
      ("粤语", ["yue", "粤语", "粵語", "cantonese"]),
      ("中文", ["zh", "zho", "chi", "chs", "cht", "cmn", "中文", "国语", "國語", "mandarin"]),
      ("日语", ["ja", "jpn", "日语", "日語"]),
      ("英语", ["en", "eng", "英语", "英語"]),
      ("韩语", ["ko", "kor", "韩语", "韓語"]),
    ] where !Set(tokens).isDisjoint(with: codes) { return language }
    return nil
  }

  private func rows(_ kind: String, info: SessionInfo, offline: Bool) -> [(String, String)] {
    let type = kind == "sid" ? "subtitle" : "audio"
    var choices = info.tracks.filter { $0.hasPrefix(type) }
      .enumerated().map { (String($0.offset + 1), $0.element) }
    if kind == "aid", !offline {
      let count = choices.count
      choices += info.externalAudio.enumerated().map { (String(count + $0.offset + 1), $0.element) }
    }
    if kind == "sid", !offline {
      choices += info.sidecars.indices.map { (info.sidecarKey($0), info.sidecars[$0]) }
    }
    return choices
  }

  func remember(_ kind: String, value: String, info: SessionInfo, offline: Bool) {
    guard let scope else { return }
    let key = "track.\(kind)." + scope
    if value == "no" {
      defaults.set("no", forKey: key)
      return
    }
    let descriptor = rows(kind, info: info, offline: offline).first { $0.0 == value }?.1
    defaults.set(descriptor.flatMap(Self.language), forKey: key)
  }

  func choose(_ kind: String, info: SessionInfo, offline: Bool, native: Bool) -> String? {
    let saved = scope.flatMap { defaults.string(forKey: "track.\(kind)." + $0) }
    if saved == "no" { return saved }
    let preferred = saved ?? defaults.string(forKey: "language.\(kind)") ?? "自动"
    let group = kind == "sid" ? (defaults.string(forKey: "captionGroup") ?? "") : ""
    guard preferred != "自动" || !group.isEmpty else { return nil }
    let matches = rows(kind, info: info, offline: offline).filter { key, row in
      if kind == "sid", native, Int(key) != nil, !SubtitleWindow.supports(row) { return false }
      let excluded = ["commentary", "hearing impaired", "sdh", "注释", "解说", "听障", "导演评论"]
      guard !excluded.contains(where: { row.localizedCaseInsensitiveContains($0) }) else {
        return false
      }
      return preferred == "自动" || Self.language(row) == preferred
    }
    if !group.isEmpty,
      let match = matches.first(where: { $0.1.localizedCaseInsensitiveContains(group) })
    {
      return match.0
    }
    return preferred == "自动" ? nil : matches.first?.0
  }

  func apply(to info: SessionInfo, offline: Bool, native: Bool) -> SessionInfo {
    var result = info
    result.audio = info.restoredAudio(offline: offline)
    if let audio = choose("aid", info: info, offline: offline, native: native) {
      result.audio = audio
    }
    if let subtitle = choose("sid", info: info, offline: offline, native: native) {
      result.subtitle = subtitle
    }
    return result
  }
}

struct LanguageOptions: View {
  @AppStorage("language.aid") private var audio = "自动"
  @AppStorage("language.sid") private var subtitle = "自动"
  @AppStorage("captionGroup") private var group = ""
  let preferences: TrackPreferences?

  var body: some View {
    Section {
      language("首选音轨", $audio)
      language("首选字幕", $subtitle)
      TextField("优先字幕组（文件名关键词）", text: $group)
      if let preferences, let scope = preferences.scope {
        Button("清除此作品的选轨偏好") {
          for kind in ["aid", "sid"] {
            preferences.defaults.removeObject(forKey: "track.\(kind)." + scope)
          }
        }
      }
    } header: {
      Text("跨集选轨")
    } footer: {
      Text("下次打开影片生效。手动选择的音轨和字幕语言按作品优先使用，无法识别语言时沿用默认选择。")
    }
  }

  private func language(_ label: String, _ value: Binding<String>) -> some View {
    Picker(label, selection: value) {
      ForEach(["自动", "中文", "粤语", "日语", "英语", "韩语"], id: \.self) { Text($0) }
    }
  }
}

extension PlaybackClient {
  @MainActor func startPreferred(
    _ item: String, engine: String, mode: String, preferences: TrackPreferences
  )
    async throws -> SessionInfo
  {
    let initial = try await start(item, engine: engine, mode: mode)
    var result = preferences.apply(to: initial, offline: false, native: engine == "apple")
    guard engine == "apple", let selected = UInt32(result.audio), selected > 1,
      selected <= result.embeddedAudioCount + result.externalAudio.count
    else { return result }
    do {
      let next = try await start(item, engine: engine, audio: selected - 1)
      if let index = result.externalIndex(result.audio),
        !next.externalAudio.indices.contains(index)
          || result.externalAudio[index] != next.externalAudio[index]
      {
        await close(next.session)
        throw URLError(.resourceUnavailable)
      }
      await close(initial.session)
      result = preferences.apply(to: next, offline: false, native: true)
      result.audio = String(selected)
    } catch {
      // An unavailable preferred track must not prevent default playback.
      result.audio = "1"
    }
    return result
  }
}
