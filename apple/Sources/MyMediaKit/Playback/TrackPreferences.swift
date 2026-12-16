import Foundation
import SwiftUI

struct TrackPreferences {
  let scope: String?
  let defaults: UserDefaults

  init(_ clip: Clip, server: String, defaults: UserDefaults = .standard) {
    self.defaults = defaults
    let identifiers = [server, clip.libraryID, clip.series, clip.detail("year")]
    let movie = clip.workKey.isEmpty ? clip.id : clip.workKey
    let components =
      clip.series.isEmpty ? [server, clip.libraryID, "film", movie, ""] : identifiers
    scope =
      clip.series.isEmpty && movie.isEmpty
      ? nil : components.map { "\($0.utf8.count):\($0)" }.joined()
  }

  var rate: Double {
    let local = scope.map { defaults.double(forKey: "rate." + $0) } ?? 0
    let global = defaults.double(forKey: "defaultRate")
    if (0.5...2).contains(local) { return local }
    return (0.5...2).contains(global) ? global : 1
  }

  func rule(_ kind: String) -> SkipRule {
    let key = "skip." + kind
    let local = scope.flatMap { defaults.string(forKey: key + "." + $0) }
    return local.flatMap(SkipRule.init) ?? defaults.string(forKey: key).flatMap(SkipRule.init)
      ?? .first
  }

  static func language(_ row: String) -> String? {
    let tokens = Set(row.lowercased().components(separatedBy: CharacterSet.alphanumerics.inverted))
    for (language, codes) in [
      ("粤语", ["yue", "粤语", "粵語", "cantonese"]),
      (
        "中文",
        [
          "zh", "zho", "chi", "chs", "cht", "cmn", "中文", "国语", "國語", "普通话", "普通話",
          "mandarin", "chinese", "sc", "tc", "gb", "big5", "简体", "簡體", "繁体", "繁體",
          "简中", "簡中", "繁中", "简体中文", "簡體中文", "繁体中文", "繁體中文", "中英", "中日",
          "中英双语", "中英雙語", "中日双语", "中日雙語",
        ]
      ),
      ("日语", ["ja", "jpn", "japanese", "日语", "日語"]),
      ("英语", ["en", "eng", "english", "英语", "英語"]),
      ("韩语", ["ko", "kor", "korean", "韩语", "韓語"]),
    ] where !tokens.isDisjoint(with: codes) { return language }
    return nil
  }

  private static func scriptRank(_ row: String) -> Int {
    let tokens = Set(row.lowercased().components(separatedBy: CharacterSet.alphanumerics.inverted))
    if !tokens.isDisjoint(with: ["chs", "hans", "sc", "gb", "cn"])
      || row.contains("简") || row.contains("簡") { return 0 }
    if !tokens.isDisjoint(with: ["cht", "hant", "tc", "big5", "tw"])
      || row.contains("繁") { return 2 }
    return 1
  }

  private func rows(_ kind: String, info: SessionInfo, offline: Bool) -> [(String, String)] {
    let type = kind == "sid" ? "subtitle" : "audio"
    var choices = info.tracks.filter { $0.hasPrefix(type) }
      .enumerated().map { (String($0.offset + 1), $0.element) }
    if kind == "aid" {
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

  private func choose(_ kind: String, info: SessionInfo, offline: Bool, native: Bool) -> String? {
    let saved = scope.flatMap { defaults.string(forKey: "track.\(kind)." + $0) }
    if saved == "no" { return saved }
    var priorities = [saved]
    if kind == "sid", defaults.bool(forKey: "captionFollowAudio") {
      let tracks = rows("aid", info: info, offline: offline)
      let useFirst = (native || tracks.count == 1) && ["", "auto"].contains(info.audio)
      let key = useFirst ? "1" : info.audio
      if let audio = tracks.first(where: { $0.0 == key }) {
        priorities.append(Self.language(audio.1))
      }
    }
    priorities.append(defaults.string(forKey: "language.\(kind)"))
    priorities.append(defaults.string(forKey: "fallback.\(kind)"))
    let languages = priorities.compactMap { $0 }.filter { !$0.isEmpty && $0 != "自动" }
    let group = kind == "sid" ? (defaults.string(forKey: "captionGroup") ?? "") : ""
    let matches = rows(kind, info: info, offline: offline).filter { key, row in
      if kind == "sid", native, Int(key) != nil, !SubtitleWindow.supports(row) { return false }
      let excluded = [
        "commentary", "hearing impaired", "hearing_impaired", "sdh", "注释", "註釋", "解说",
        "解說", "听障", "聽障", "导演评论", "導演評論",
      ]
      return !excluded.contains(where: { row.localizedCaseInsensitiveContains($0) })
    }
    let preferredGroup = matches.filter {
      !group.isEmpty && $0.1.localizedCaseInsensitiveContains(group)
    }
    if languages.isEmpty, let match = preferredGroup.first { return match.0 }
    for language in languages {
      if let match = preferredGroup.first(where: { Self.language($0.1) == language })
        ?? matches.first(where: { Self.language($0.1) == language })
      {
        return match.0
      }
    }
    // Only apply defaults when there is no explicit selection to restore.
    let restored = kind == "sid" ? info.subtitle : info.audio
    guard restored.isEmpty || restored == "auto" else { return nil }
    let chinese = matches.filter { Self.language($0.1) == "中文" }
    if kind == "sid" {
      return chinese.min { Self.scriptRank($0.1) < Self.scriptRank($1.1) }?.0
    }
    return chinese.first?.0 ?? matches.first { Self.language($0.1) == "粤语" }?.0
  }

  func apply(to info: SessionInfo, offline: Bool, native: Bool, forcedAudio: String? = nil)
    -> SessionInfo
  {
    var result = info
    if offline && native { result.externalAudio = [] }
    result.audio =
      forcedAudio ?? choose("aid", info: result, offline: offline, native: native)
      ?? info.restoredAudio(offline: offline && (native || info.externalAudio.isEmpty))
    if let subtitle = choose("sid", info: result, offline: offline, native: native) {
      result.subtitle = subtitle
    }
    return result
  }
}

struct LanguageOptions: View {
  @AppStorage("language.aid") private var audio = "自动"
  @AppStorage("language.sid") private var subtitle = "自动"
  @AppStorage("fallback.aid") private var fallbackAudio = "自动"
  @AppStorage("fallback.sid") private var fallbackSubtitle = "自动"
  @AppStorage("captionFollowAudio") private var followAudio = false
  @AppStorage("captionGroup") private var group = ""
  let preferences: TrackPreferences?
  var onChange: () -> Void = {}

  var body: some View {
    Section {
      language("首选音轨", $audio)
      language("备选音轨", $fallbackAudio)
      Toggle("优先匹配音轨语言的字幕", isOn: $followAudio)
      language("首选字幕", $subtitle)
      language("备选字幕", $fallbackSubtitle)
      TextField("优先字幕组（文件名关键词）", text: $group)
      if let preferences, let scope = preferences.scope {
        Button("清除此作品的选轨偏好") {
          for kind in ["aid", "sid"] {
            preferences.defaults.removeObject(forKey: "track.\(kind)." + scope)
          }
          onChange()
        }
      }
    } header: {
      Text("跨集选轨")
    } footer: {
      Text("下次打开影片生效。先按作品记忆选轨，再按设置匹配同语字幕，最后尝试首选和备选语言。同语言优先匹配字幕组。自动模式优先中文字幕和中文音轨。")
    }
    .onChange(of: [audio, fallbackAudio, subtitle, fallbackSubtitle, group]) { onChange() }
    .onChange(of: followAudio) { onChange() }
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
      result = preferences.apply(
        to: next, offline: false, native: true, forcedAudio: String(selected))
    } catch {
      // An unavailable preferred track must not prevent default playback.
      result = preferences.apply(to: initial, offline: false, native: true, forcedAudio: "1")
    }
    return result
  }
}
