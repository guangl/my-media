import SwiftUI

extension PlayerScreen {
  var options: some View {
    VStack(spacing: 0) {
      HStack {
        Text("播放设置").font(.title2.bold())
        Spacer()
        Button("完成") { settings = false }.buttonStyle(.plain)
          .foregroundStyle(Cinema.accent).keyboardShortcut(.cancelAction)
      }.padding(20)
      Divider()
      Form {
        preferences
        if let info = player.info {
          mediaOptions(info)
          CaptionControls(model: player)
          if player.offline == nil { CaptionJobs(client: client, clip: clip).id(clip.id) }
        }
      }.formStyle(.grouped).scrollContentBackground(.hidden)
    }.background(Cinema.background).tint(Cinema.accent).preferredColorScheme(.dark)
      #if os(macOS)
        .frame(width: 440, height: 440)
      #endif
  }

  private var preferences: some View {
    Section {
      HStack {
        Label("播放速度", systemImage: "speedometer")
        Spacer()
        speedMenu.fixedSize()
      }
      Picker(selection: $repeatMode) {
        Text("连续播放").tag("next")
        Text("播完暂停").tag("stop")
        Text("单集循环").tag("one")
        Text("列表循环").tag("loop")
        Text("随机播放").tag("shuffle")
      } label: {
        Label("片尾操作", systemImage: "play.rectangle.on.rectangle")
      }
      HStack {
        Label("定时暂停", systemImage: "timer")
        Spacer()
        Menu(sleep?.formatted(date: .omitted, time: .shortened) ?? "关闭") {
          ForEach([15, 30, 45, 60], id: \.self) { minutes in
            Button("\(minutes) 分钟") { sleep = Date().addingTimeInterval(Double(minutes * 60)) }
          }
          if sleep != nil { Button("取消定时") { sleep = nil } }
        }.fixedSize()
      }
    }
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
      if info.hasSubtitles {
        trackPicker(info, "subtitle", "字幕", "sid")
      }
      if player.engine == "mpv" || info.hasSubtitles || player.importedCaptions != nil {
        DisclosureGroup("声音与字幕同步") { timingControls(info) }
      }
    }
  }
  @ViewBuilder private func timingControls(_ info: SessionInfo) -> some View {
    @Bindable var model = player
    if player.engine == "mpv" {
      Stepper("音频延迟 \(model.audioDelay) 毫秒", value: $model.audioDelay, in: -5000...5000, step: 50)
    }
    if info.hasSubtitles || model.importedCaptions != nil {
      Stepper(
        "字幕延迟 \(model.subtitleDelay) 毫秒", value: $model.subtitleDelay, in: -30000...30000, step: 100
      )
    }
    if model.audioDelay != 0 || model.subtitleDelay != 0 {
      Button("重置本集同步偏移") {
        model.resetTiming()
      }
    }
  }

  private func subtitleTitle(_ row: String, index: Int) -> String {
    let language = TrackPreferences.language(row) ?? "字幕"
    return "\(language) · \(index + 1)"
  }

  func trackPicker(_ info: SessionInfo, _ type: String, _ title: String, _ key: String)
    -> some View
  {
    let rows =
      info.tracks.filter { $0.hasPrefix(type) }
      + (key == "aid" ? info.externalAudio : [])
    return Picker(
      title,
      selection: Binding(
        get: { key == "aid" ? player.audio : player.subtitle },
        set: { value in
          sessionControls.tracks[key] = SessionTrack(
            key, value: value, info: info, offline: player.offline != nil)
          player.endPreload()
          player.track(key, value: value)
        })
    ) {
      Text(key == "sid" && player.engine == "apple" ? "默认（关闭）" : "自动").tag("auto")
      Text("关闭").tag("no")
      if key == "sid", player.offline == nil {
        ForEach(info.sidecars.indices, id: \.self) { index in
          Text("外挂 · " + info.sidecars[index]).tag(info.sidecarKey(index))
        }
      }
      ForEach(rows.indices, id: \.self) { index in
        Text(subtitleTitle(rows[index], index: index)).tag(String(index + 1))
          .disabled(
            key == "sid" && player.engine == "apple" && !SubtitleWindow.supports(rows[index]))
      }
    }
  }
}

extension PlayerModel {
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

  func resetTiming() {
    audioDelay = 0
    subtitleDelay = 0
  }
}

struct PlaybackDiagnostics: View {
  let player: PlayerModel
  let info: SessionInfo
  @State private var measurement = ""
  @State private var elapsed: Double?
  @State private var reachable: Bool?
  @State private var test = ""

  var body: some View {
    if player.offline == nil {
      Group {
        if let elapsed {
          Text(String(format: "播放服务往返 %.0f 毫秒", elapsed * 1000))
        } else if reachable == false {
          Text("播放服务探测失败")
        } else {
          Text("正在测量服务延迟")
        }
      }.task(id: info.session) {
        measurement = ""
        elapsed = nil
        reachable = nil
        while !Task.isCancelled {
          let sample = try? await player.client.probe(info, head: true)
          guard !Task.isCancelled else { return }
          elapsed = sample?.seconds
          reachable = sample != nil
          do { try await Task.sleep(for: .seconds(5)) } catch { return }
        }
      }
      HStack {
        Button("局域网测速") { test = "network" }
        if info.mode == "direct" { Button("测试直放速度") { test = "direct" } }
      }.buttonStyle(.borderless).disabled(!test.isEmpty)
        .task(id: [test, info.session]) {
          guard !test.isEmpty else { return }
          measurement = "测速中"
          let result =
            test == "direct"
            ? await player.client.measure(info) : await player.client.measureNetwork(info)
          guard !Task.isCancelled else { return }
          measurement = result
          test = ""
        }
      if !measurement.isEmpty { Text(measurement) }
    }
    if let reason = player.policy.diagnosis(
      waiting: player.waiting, offline: player.offline != nil, buffer: player.buffer,
      reachable: reachable)
    {
      Text(reason)
    }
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
